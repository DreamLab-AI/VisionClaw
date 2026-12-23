extends "res://addons/gut/test.gd"
const GraphScene := preload("res://scripts/graph_scene.gd")

# One press per action: the real GraphScene frame loop driven by scripted XR trackers
# (no XR runtime, no backend). A press belongs to whatever its rising edge landed on
# until the trigger is let go, so a held trigger never clicks, grabs or selects.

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


func test_a_press_on_a_button_clicks_once() -> void:
	var scene: Node3D = await _make_scene()
	var c: Array = await _open_case(scene)
	_aim_hud(scene, RIGHT, c[0])
	_step(scene, 2)
	_trigger(RIGHT, 0.9)
	_step(scene, 5)
	assert_eq(c[1].size(), 1, "one pull on Approve is one click")
	_trigger(RIGHT, 0.0)
	_step(scene, 2)
	_trigger(RIGHT, 0.9)
	_step(scene, 2)
	assert_eq(c[1].size(), 2, "and the next pull is the next click")
	await _free(scene)


func test_a_held_trigger_entering_the_hud_over_approve_does_nothing() -> void:
	var scene: Node3D = await _make_scene()
	var c: Array = await _open_case(scene)
	_aim_off(scene, RIGHT)
	_step(scene, 2)
	_trigger(RIGHT, 0.9)
	_step(scene, 2)
	_aim_hud(scene, RIGHT, c[0])
	_step(scene, 5)
	assert_eq(c[1].size(), 0, "the press began elsewhere")
	assert_eq((c[0] as Button).text, "Approve", "Approve is not armed")
	# Leaving and coming back with the trigger still in is no press either.
	_aim_off(scene, RIGHT)
	_step(scene, 2)
	_aim_hud(scene, RIGHT, c[0])
	_step(scene, 2)
	assert_eq(c[1].size(), 0)
	await _free(scene)


func test_a_trigger_wavering_at_the_old_threshold_clicks_at_most_once() -> void:
	var scene: Node3D = await _make_scene()
	var c: Array = await _open_case(scene)
	_aim_hud(scene, RIGHT, c[0])
	_step(scene, 2)
	for v: float in [0.59, 0.61, 0.59, 0.61, 0.59, 0.61]:
		_trigger(RIGHT, v)
		_step(scene)
	assert_lt(c[1].size(), 2, "0.59/0.61 is at most one click")
	for v: float in [0.69, 0.71, 0.69, 0.71, 0.69]:
		_trigger(RIGHT, v)
		_step(scene)
	assert_eq(c[1].size(), 1, "and so is a waver at the press threshold")
	await _free(scene)


func test_a_trigger_held_through_a_tracking_dropout_is_not_a_new_press() -> void:
	var scene: Node3D = await _make_scene()
	var c: Array = await _open_case(scene)
	_aim_hud(scene, RIGHT, c[0])
	_step(scene, 2)
	_trigger(RIGHT, 0.9)
	_step(scene, 2)
	_lose(RIGHT)
	_step(scene, 2)
	_aim_hud(scene, RIGHT, c[0])
	_step(scene, 2)
	assert_eq(c[1].size(), 1, "the wand came back with the trigger still in")
	await _free(scene)


func test_a_press_reaches_the_button_whichever_hand_hovers_there() -> void:
	var scene: Node3D = await _make_scene()
	var c: Array = await _open_case(scene)
	_aim_hud(scene, RIGHT, c[0])
	_aim_hud(scene, LEFT, c[0])
	_step(scene, 2)
	_trigger(LEFT, 0.9)
	_step(scene, 2)
	assert_eq(c[1].size(), 1, "the left hand's press is not lost to the idle right one")
	await _free(scene)


# --- the radial menu ------------------------------------------------------------------

# Opens the menu 1.5 m along +X with one item; returns [centre, corner, fired].
func _open_radial(scene: Node3D) -> Array:
	var fired := []
	var at := Vector3(1.5, 1.4, 0.0)
	scene._radial.item_selected.connect(func(a: String) -> void: fired.append(a))
	scene._radial.open([{"label": "One", "action": "noop"}], at)
	scene._radial.look_at(Vector3(0.0, 1.4, 0.0), Vector3.UP)
	scene._radial.rotate_object_local(Vector3.UP, PI)
	await get_tree().process_frame
	return [at, at + Vector3(0.0, 0.28, 0.0), fired]


func test_a_press_that_left_the_menu_does_not_fire_on_its_return() -> void:
	var scene: Node3D = await _make_scene()
	var m: Array = await _open_radial(scene)
	_aim_node(scene, RIGHT, m[1])
	_step(scene, 2)
	_trigger(RIGHT, 0.9)
	_step(scene, 2)
	assert_true(scene._radial_trigger_was_down, "precondition: the press landed on the menu, off its item")
	_aim_off(scene, RIGHT)
	_step(scene, 2)
	_aim_node(scene, RIGHT, m[0])
	_step(scene, 3)
	assert_eq(m[2], [], "the same pull, back on the item, is not a new click")
	_trigger(RIGHT, 0.0)
	_step(scene, 2)
	_trigger(RIGHT, 0.9)
	_step(scene, 2)
	assert_eq(m[2], ["noop"], "a fresh pull is")
	await _free(scene)


# --- nodes --------------------------------------------------------------------------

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


func test_a_press_on_a_node_grabs_it() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	_aim_node(scene, RIGHT, at[5])
	_step(scene, 2)
	assert_eq(scene._grab_id[RIGHT], -1, "pointing alone holds nothing")
	_trigger(RIGHT, 0.9)
	_step(scene)
	assert_eq(scene._grab_id[RIGHT], 5, "positive control: a fresh press on the node grabs it")
	_trigger(RIGHT, 0.0)
	_step(scene)
	assert_eq(scene._grab_id[RIGHT], -1)
	await _free(scene)


func test_a_hud_press_then_a_sweep_across_a_node_grabs_nothing() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	var c: Array = await _open_case(scene)
	_aim_hud(scene, RIGHT, c[0])
	_step(scene, 2)
	_trigger(RIGHT, 0.9)
	_step(scene, 2)
	assert_eq(c[1].size(), 1, "precondition: the press was the button's")
	_aim_node(scene, RIGHT, at[5])
	_step(scene, 5)
	assert_eq(scene._grab_id[RIGHT], -1, "the press is still the HUD's")
	assert_ne(scene._sel_node, 5, "and selects nothing")
	await _free(scene)


func test_a_press_on_empty_space_then_a_sweep_grabs_nothing() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	_aim_off(scene, RIGHT)
	_step(scene, 2)
	_trigger(RIGHT, 0.9)
	_step(scene, 2)
	_aim_node(scene, RIGHT, at[5])
	_step(scene, 5)
	assert_eq(scene._grab_id[RIGHT], -1, "a grab starts only on the press's rising edge")
	await _free(scene)


func test_the_frame_after_a_double_click_grabs_nothing() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	_aim_node(scene, RIGHT, at[5])
	_step(scene, 2)
	for v: float in [0.9, 0.0, 0.9]:
		_trigger(RIGHT, v)
		_step(scene)
	assert_eq(scene._dc_last_id[RIGHT], -1, "precondition: the second press was the double-click")
	assert_eq(scene._grab_id[RIGHT], -1, "the double-click itself grabs nothing")
	_step(scene, 3)
	assert_eq(scene._grab_id[RIGHT], -1, "nor does the held trigger after it")
	# The handler refuses too, not only the edge gate in front of it.
	scene._grab_eval_hand = RIGHT
	scene._grab_eval_vol = &"knowledge"
	scene._on_node_grabbed(5, Vector3.ZERO)
	assert_eq(scene._grab_id[RIGHT], -1, "a used press stays used")
	await _free(scene)


# --- agents: one press, one selection -------------------------------------------------

class FakeArbiter:
	extends RefCounted
	var consumed: Array = []
	var down: Array = [false, false]

	func begin_frame() -> void: consumed.clear()
	func push_controller(h: int, _o: Vector3, _d: Vector3, _p: float, _t: bool, d: bool) -> void: down[h] = d
	func consume_press(h: int) -> void: consumed.append(h)
	func set_gaze(_o: Vector3, _d: Vector3) -> void: pass
	func set_candidates(_i: PackedInt32Array, _p: PackedVector3Array, _r: PackedFloat32Array) -> void: pass
	func tick(_f: bool, _n: int, _d: int) -> int: return -1


func test_a_hud_press_is_consumed_for_the_agent_arbiter_until_release() -> void:
	var scene: Node3D = await _make_scene()
	var c: Array = await _open_case(scene)
	var agent := Node3D.new()
	add_child_autofree(agent)
	scene._agents = {"a": agent}
	var arb := FakeArbiter.new()
	scene._selection = arb
	(scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).current = true
	var tick := func() -> void:
		scene._update_presses()
		scene._arbitrate_pointers()
		scene._update_hud_pointer()
		scene._update_volume_trigger()
		scene._update_selection(0.016)
	_aim_hud(scene, RIGHT, c[0])
	tick.call()
	assert_eq(arb.consumed, [], "no press, nothing consumed")
	_trigger(RIGHT, 0.9)
	tick.call()
	assert_true(arb.down[RIGHT], "the hand is still pushed, so its edges advance")
	assert_eq(arb.consumed, [RIGHT])
	_aim_off(scene, RIGHT)
	tick.call()
	assert_eq(arb.consumed, [RIGHT], "still consumed once the ray is off the panel")
	_trigger(RIGHT, 0.0)
	tick.call()
	assert_eq(arb.consumed, [])
	_trigger(RIGHT, 0.9)
	tick.call()
	assert_eq(arb.consumed, [], "a press on empty space is the arbiter's to resolve")
	scene._agents = {}
	await _free(scene)


func test_an_agent_in_front_of_a_node_takes_the_press() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	var eye := Vector3(0.0, 1.4, 0.0)
	var agent := Node3D.new()
	add_child_autofree(agent)
	scene._agents = {"a": agent}
	agent.global_position = eye.lerp(at[5], 0.5)
	assert_eq(scene.trigger_pick(eye, at[5] - eye, false, RIGHT), "agent", "nearer body wins")
	assert_true(GraphScene.claim_blocks_drag("agent", &""), "and the node behind is not dragged")
	agent.global_position = eye.lerp(at[5], 1.2)
	assert_eq(scene.trigger_pick(eye, at[5] - eye, false, RIGHT), "node", "an agent behind the node does not")
	agent.global_position = at[5] + Vector3(0.0, 0.12, 0.0)
	assert_eq(scene.trigger_pick(eye, at[5] - eye, false, RIGHT), "node", "nor does one merely beside it")
	scene._agents = {}
	await _free(scene)


func test_an_agent_keeps_the_press_from_a_node_only_the_grab_tube_catches() -> void:
	var scene: Node3D = await _make_scene()
	var at := _seed(scene)
	# Close to the node, where the tube is wider than the cone.
	var eye: Vector3 = at[5] + (Vector3(0.0, 1.4, 0.0) - at[5]).normalized() * 0.5
	var agent := Node3D.new()
	add_child_autofree(agent)
	var tick := func() -> void:
		scene._update_presses()
		scene._update_volume_trigger()
		scene._update_interaction()
	# Beside the node: outside the 1.5 degree cone, inside the node's grab tube.
	var to: Vector3 = at[5] - eye
	var side: Vector3 = to.cross(Vector3.UP).normalized()
	var reach: float = scene._node_radius(&"knowledge") + GraphScene.GRAB_TUBE_MARGIN_M
	var target := Vector3.INF
	for s: float in [1.0, -1.0]:
		var p: Vector3 = at[5] + side * s * (reach - 0.002)
		if scene._pick_volume_node(eye, p - eye).is_empty():
			target = p
	assert_ne(target, Vector3.INF, "the cone must miss for this test to mean anything")
	_aim(scene, RIGHT, eye, target)
	tick.call()
	_trigger(RIGHT, 0.9)
	tick.call()
	assert_eq(scene._grab_id[RIGHT], 5, "positive control: with no agent the tube catches it")
	_trigger(RIGHT, 0.0)
	tick.call()
	scene._dc_last_id[RIGHT] = -1
	agent.global_position = eye.lerp(target, 0.5)
	scene._agents = {"a": agent}
	_trigger(RIGHT, 0.9)
	tick.call()
	assert_eq(scene._grab_id[RIGHT], -1, "the node behind the agent is not grabbed")
	assert_eq(scene._trigger_claim[RIGHT], "agent")
	assert_false(scene._press_is_spent(RIGHT, 0.9), "so the arbiter may select the agent")
	scene._agents = {}
	await _free(scene)


# --- grips -----------------------------------------------------------------------------

func _panel_centre(scene: Node3D) -> Vector3:
	return (scene.hud.get_node("HudPanel") as Node3D).global_position


func test_a_closed_hand_passing_the_hud_does_not_pick_it_up() -> void:
	var scene: Node3D = await _make_scene()
	_aim_off(scene, RIGHT)
	_step(scene, 2)
	_grip(RIGHT, 0.9)
	_step(scene, 2)
	var p := _panel_centre(scene)
	_aim(scene, RIGHT, p + Vector3(0.0, 0.05, 0.0), p + Vector3(0.0, 5.0, 0.0))
	_step(scene, 2)
	assert_null(scene._hud_grab_controller, "the squeeze began elsewhere")
	_grip(RIGHT, 0.0)
	_step(scene)
	_grip(RIGHT, 0.9)
	_step(scene)
	assert_eq(scene._hud_grab_controller, scene.right_controller, "a squeeze at the panel carries it")
	await _free(scene)


func test_a_box_grip_keeps_the_other_hand_off_the_hud() -> void:
	var scene: Node3D = await _make_scene()
	var p := _panel_centre(scene)
	_aim(scene, RIGHT, p + Vector3(0.0, 0.05, 0.0), p + Vector3(0.0, 5.0, 0.0))
	_aim_off(scene, LEFT)
	_step(scene, 2)
	scene._box_pending_ctrl = scene.left_controller
	_grip(RIGHT, 0.9)
	scene._update_presses()
	scene._update_hud_grab()
	assert_null(scene._hud_grab_controller, "a pending box grip refuses it")
	scene._box_pending_ctrl = null
	scene._box_grab_ctrl = scene.left_controller
	scene._update_hud_grab()
	assert_null(scene._hud_grab_controller, "and so does a held one")
	scene._box_grab_ctrl = null
	scene._update_hud_grab()
	assert_eq(scene._hud_grab_controller, scene.right_controller, "positive control")
	await _free(scene)
