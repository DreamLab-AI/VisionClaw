extends Node3D

## Bare hands as controllers (ADR-2242).
##
## Reads the joints Godot's `XRHandTracker`s report, has `HandGestures`
## (rust/src/hand_gesture.rs) turn them into a ray, a trigger, a grip and a Menu button,
## and writes those to a virtual `XRControllerTracker` per hand. While a hand is in use its
## `XRController3D` listens to that tracker instead of the real one, so every press, pick,
## grab and two-hand gesture of graph_scene.gd works for hands with no second code path.
##
## A held controller always wins. When the source changes, or a hand vanishes for longer
## than a moment, the controller node is untracked for at least a frame, and that is what
## ends every press and grab.
##
## Also draws the hands: one MultiMesh of capsules each.

signal source_changed(bare_hands: bool)

const XRTheme := preload("res://scripts/xr_theme.gd")
const JOINTS: int = 26  # XRHandTracker.HAND_JOINT_MAX
const HAND_TRACKERS: Array[StringName] = [&"/user/hand_tracker/left", &"/user/hand_tracker/right"]
const VIRTUAL_TRACKERS: Array[StringName] = [&"visionclaw/left_hand", &"visionclaw/right_hand"]
const POSE := &"aim"
# XRNode3D counts as active while its tracker has ever had the pose it names, tracked or
# not. Naming none is what makes a hand that is gone read as gone.
const NO_POSE := &"none"
const BONES: int = 23
const COLOUR := Color(0.62, 0.78, 0.92)
const COLOUR_HELD := Color(0.45, 1.0, 0.55)

var _gestures: RefCounted = null
var _controllers: Array[XRController3D] = []
var _real_trackers: Array[StringName] = []
var _virtual: Array[XRControllerTracker] = []
# The real tracker is given back one frame after the hand is dropped.
var _hand_back: Array[bool] = [false, false]
var _meshes: Array[MultiMeshInstance3D] = []
var _materials: Array[StandardMaterial3D] = []
var _palm_hint: Label3D = null
var _joints: PackedVector3Array = PackedVector3Array()
var _bare: bool = false
var _focused: bool = true


## `controllers` are the left and right controller nodes. Call once, inside the XR origin.
func setup(controllers: Array[XRController3D]) -> void:
	if not ClassDB.class_exists("HandGestures"):
		return  # an older native library: controllers only
	_gestures = HandGestures.create()
	_controllers = controllers
	for hand: int in 2:
		_real_trackers.append(controllers[hand].tracker)
		var t := XRControllerTracker.new()
		t.name = VIRTUAL_TRACKERS[hand]
		t.description = "VisionClaw bare hand"
		t.hand = XRPositionalTracker.TRACKER_HAND_LEFT if hand == 0 else XRPositionalTracker.TRACKER_HAND_RIGHT
		XRServer.add_tracker(t)
		_virtual.append(t)
		_blank(hand)
		_meshes.append(_make_mesh(hand))


func _exit_tree() -> void:
	for t: XRControllerTracker in _virtual:
		XRServer.remove_tracker(t)
	_virtual.clear()
	_gestures = null


func _make_mesh(hand: int) -> MultiMeshInstance3D:
	var capsule := CapsuleMesh.new()
	capsule.radius = 1.0
	capsule.height = 2.0
	capsule.radial_segments = 6
	capsule.rings = 1
	var mat := StandardMaterial3D.new()
	mat.albedo_color = COLOUR
	mat.roughness = 0.8
	# Readable in any scene light, and still shaded enough to show the shape.
	mat.emission_enabled = true
	mat.emission = COLOUR * 0.35
	# Drawn after the panels, which skip the depth test and would paint over a hand.
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	mat.depth_draw_mode = BaseMaterial3D.DEPTH_DRAW_ALWAYS
	mat.render_priority = XRTheme.HAND_PRIORITY
	capsule.material = mat
	_materials.append(mat)
	var mm := MultiMesh.new()
	mm.transform_format = MultiMesh.TRANSFORM_3D
	mm.mesh = capsule
	mm.instance_count = BONES
	var inst := MultiMeshInstance3D.new()
	inst.name = "LeftHand" if hand == 0 else "RightHand"
	inst.multimesh = mm
	inst.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	inst.visible = false
	add_child(inst)
	return inst


## One frame, before anything reads the controllers. `head` is the camera in the origin's
## space; `panels` are the quads a finger may press, as {node, size}.
func step(delta: float, head: Transform3D, panels: Array[Dictionary]) -> void:
	if _gestures == null or not _focused:
		return
	# Joints, head and panels meet in tracking space.
	var frame: Transform3D = XRServer.get_reference_frame()
	transform = frame
	var surfaces: Variant = null
	for hand: int in 2:
		if _hand_back[hand]:
			_hand_back[hand] = false
			_listen(hand, _real_trackers[hand])
		var tracker := XRServer.get_tracker(HAND_TRACKERS[hand]) as XRHandTracker
		var tracked: bool = tracker != null and is_bare(tracker) and _read_joints(tracker)
		if not tracked and not is_hand(hand):
			_gestures.step_source(hand, _controller_held(hand), false, delta)
			continue
		if _gestures.step_source(hand, _controller_held(hand), tracked, delta):
			_blank(hand)
			_listen(hand, VIRTUAL_TRACKERS[hand])
			_hand_back[hand] = not is_hand(hand)
			_meshes[hand].visible = false
			_tell_source()
			continue
		if not is_hand(hand):
			continue
		if surfaces == null:
			surfaces = _surfaces(panels)
		_gestures.step(hand, _joints if tracked else PackedVector3Array(), frame.affine_inverse() * head, surfaces, delta)
		_write(hand)
		_draw_hand(hand, tracked)
	_update_palm_hint()


## Without the headset's focus (its own menu is up, or the app is paused) the joints are
## not ours: every hold ends at once, the hands are hidden, and each must be seen open again.
func set_focused(on: bool) -> void:
	_focused = on
	if on or _gestures == null:
		return
	for hand: int in 2:
		if is_hand(hand):
			_gestures.release(hand)
			_blank(hand)
			_meshes[hand].visible = false
	_update_palm_hint()


## Whether these joints are a bare hand, not fingers inferred from a held controller.
static func is_bare(tracker: XRHandTracker) -> bool:
	return tracker.has_tracking_data and tracker.hand_tracking_source in [
		XRHandTracker.HAND_TRACKING_SOURCE_UNKNOWN, XRHandTracker.HAND_TRACKING_SOURCE_UNOBSTRUCTED]


# Whether a real controller is tracked in this hand. The runtime's own hand profile, which
# feeds the same tracker, is not one.
func _controller_held(hand: int) -> bool:
	var t := XRServer.get_tracker(_real_trackers[hand]) as XRPositionalTracker
	if t == null or t.profile.contains("hand_interaction"):
		return false
	var pose: XRPose = t.get_pose(POSE)
	return pose != null and pose.has_tracking_data


# Fills `_joints`; false when any joint has no valid position.
func _read_joints(tracker: XRHandTracker) -> bool:
	_joints.resize(JOINTS)
	for j: int in JOINTS:
		if not (tracker.get_hand_joint_flags(j) & XRHandTracker.HAND_JOINT_FLAG_POSITION_VALID):
			return false
		_joints[j] = tracker.get_hand_joint_transform(j).origin
	return true


func _surfaces(panels: Array[Dictionary]) -> PackedVector3Array:
	var out := PackedVector3Array()
	var to_tracking: Transform3D = global_transform.affine_inverse()
	for p: Dictionary in panels:
		var x: Transform3D = to_tracking * (p["node"] as Node3D).global_transform
		var size: Vector2 = p["size"]
		out.append(x.origin)
		out.append(x.basis.x * size.x * 0.5)
		out.append(x.basis.y * size.y * 0.5)
	return out


func _listen(hand: int, tracker: StringName) -> void:
	_controllers[hand].tracker = tracker  # also resets the pose name
	_controllers[hand].pose = POSE if tracker == _real_trackers[hand] else NO_POSE


func _write(hand: int) -> void:
	var t: XRControllerTracker = _virtual[hand]
	if not _gestures.active(hand):
		_blank(hand)
		return
	# Inputs first: whoever reads on the pose signal sees this frame's.
	t.set_input(&"trigger", _gestures.trigger(hand))
	t.set_input(&"grip", _gestures.grip(hand))
	t.set_input(&"menu_button", _gestures.menu(hand))
	t.set_pose(POSE, _gestures.aim(hand), Vector3.ZERO, Vector3.ZERO, XRPose.XR_TRACKING_CONFIDENCE_HIGH)
	if _controllers[hand].pose != POSE:
		_controllers[hand].pose = POSE


func _blank(hand: int) -> void:
	var t: XRControllerTracker = _virtual[hand]
	t.set_input(&"trigger", 0.0)
	t.set_input(&"grip", 0.0)
	t.set_input(&"menu_button", false)
	t.set_input(&"primary", Vector2.ZERO)
	t.invalidate_pose(POSE)
	if _controllers[hand].tracker == VIRTUAL_TRACKERS[hand]:
		_controllers[hand].pose = NO_POSE


func _draw_hand(hand: int, tracked: bool) -> void:
	var inst: MultiMeshInstance3D = _meshes[hand]
	inst.visible = _gestures.active(hand)
	if not inst.visible or not tracked:
		return
	inst.multimesh.buffer = _gestures.bones(hand)
	var held: bool = _gestures.trigger(hand) >= 0.5 or _gestures.grip(hand) >= 0.5 or _gestures.menu(hand)
	var colour: Color = COLOUR_HELD if held else COLOUR
	if _materials[hand].albedo_color != colour:
		_materials[hand].albedo_color = colour
		_materials[hand].emission = colour * 0.35


# Says what holding the palm there will do, filling up as it is held.
func _update_palm_hint() -> void:
	var hand: int = 0 if _gestures.palm_charge(0) >= _gestures.palm_charge(1) else 1
	var charge: float = _gestures.palm_charge(hand)
	if charge <= 0.0:
		if _palm_hint != null:
			_palm_hint.visible = false
		return
	if _palm_hint == null:
		_palm_hint = Label3D.new()
		_palm_hint.name = "PalmHint"
		_palm_hint.billboard = BaseMaterial3D.BILLBOARD_ENABLED
		_palm_hint.no_depth_test = true
		_palm_hint.render_priority = XRTheme.HINT_PRIORITY
		_palm_hint.outline_render_priority = XRTheme.HINT_PRIORITY - 1
		_palm_hint.pixel_size = 0.0004
		_palm_hint.font_size = 48
		_palm_hint.outline_size = 12
		add_child(_palm_hint)
	var steps: int = 5
	var full: int = clampi(int(ceil(charge * steps)), 1, steps)
	_palm_hint.text = "Hold for the panel\n%s%s" % ["●".repeat(full), "○".repeat(steps - full)]
	_palm_hint.position = _gestures.aim(hand).origin + Vector3.UP * 0.12
	_palm_hint.visible = true


func _tell_source() -> void:
	var bare: bool = is_hand(0) or is_hand(1)
	if bare != _bare:
		_bare = bare
		source_changed.emit(bare)


## Whether bare hands, not controllers, drive this side.
func is_hand(hand: int) -> bool:
	return _gestures != null and _gestures.is_hand(hand)


## Whether either side is a bare hand.
func any_hand() -> bool:
	return _bare


## Whether the hand's ray should be drawn: not while its finger is at a panel or its palm is
## shown.
func shows_ray(hand: int) -> bool:
	return not is_hand(hand) or not (_gestures.touching(hand) or _gestures.palm_charge(hand) > 0.0)


## True on the frame an open palm has been held to the face long enough.
func summons() -> bool:
	return _gestures != null and ((is_hand(0) and _gestures.summon(0)) or (is_hand(1) and _gestures.summon(1)))


## The pose others are shown for this side, in the world: a controller's own, or a bare
## hand's, which a finger at a panel does not move.
func presence_pose(hand: int) -> Transform3D:
	if not is_hand(hand):
		return _controllers[hand].global_transform
	return global_transform * (_gestures.presence(hand) as Transform3D)


## Draw calls of the hands now shown, for the frame budget.
func draw_calls() -> int:
	var n: int = 0
	for m: MultiMeshInstance3D in _meshes:
		n += int(m.visible)
	return n


# --- moving about by pinch (rust Travel) ------------------------------------------

func travel_begin(hand: int) -> void:
	_gestures.travel_begin(hand)


func travelling(hand: int) -> bool:
	return _gestures != null and _gestures.travelling(hand)


## One held frame; returns the turns to make now, positive to the right.
func travel_hold(hand: int, head: Transform3D, delta: float) -> int:
	var right: Vector3 = transform.basis.inverse() * head.basis.x
	right.y = 0.0
	return _gestures.travel_hold(hand, right.normalized(), delta)


## The world point aimed at, or a vector that is not finite.
func travel_target(hand: int) -> Vector3:
	return global_transform * (_gestures.travel_target(hand) as Vector3)


## Ends the pinch; the world point to go to, or a vector that is not finite.
func travel_end(hand: int, released: bool) -> Vector3:
	return global_transform * (_gestures.travel_end(hand, released) as Vector3)
