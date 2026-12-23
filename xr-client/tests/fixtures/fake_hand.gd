extends RefCounted

## A synthetic bare hand: an `XRHandTracker` posed joint by joint, as OpenXR would fill it.
## The same hand as the tests in rust/src/hand_gesture.rs: a right hand, palm down, fingers
## along -Z, wrist at the origin; the left is its mirror.

const NAMES := [&"/user/hand_tracker/left", &"/user/hand_tracker/right"]
const PALM_UP := "palm up"  # not a finger shape: open, raised with the palm to the face

var side: int
var tracker: XRHandTracker


func _init(hand: int) -> void:
	side = hand
	tracker = XRHandTracker.new()
	tracker.name = NAMES[hand]
	tracker.hand = XRPositionalTracker.TRACKER_HAND_LEFT if hand == 0 else XRPositionalTracker.TRACKER_HAND_RIGHT
	XRServer.add_tracker(tracker)


func remove() -> void:
	XRServer.remove_tracker(tracker)


func lose() -> void:
	tracker.has_tracking_data = false


## Joint positions of `shape`: "open", "point", "pinch", "middle" (thumb to middle finger)
## or "fist".
func joints(shape: String) -> PackedVector3Array:
	var j := PackedVector3Array()
	j.resize(XRHandTracker.HAND_JOINT_MAX)
	j[0] = Vector3(0.0, -0.005, -0.05)
	var xs := [-0.025, 0.0, 0.02, 0.04]
	for f: int in 4:
		var first: int = 6 + 5 * f
		var x: float = xs[f]
		j[first] = Vector3(x * 0.6, 0.0, -0.03)
		j[first + 1] = Vector3(x, 0.0, -0.095)
		if shape == "fist" or (shape == "point" and f > 0):
			j[first + 2] = Vector3(x, -0.03, -0.115)
			j[first + 3] = Vector3(x, -0.045, -0.09)
			j[first + 4] = Vector3(x, -0.035, -0.065)
		else:
			j[first + 2] = Vector3(x, 0.0, -0.13)
			j[first + 3] = Vector3(x, 0.0, -0.155)
			j[first + 4] = Vector3(x, 0.0, -0.178)
	var thumb := Vector3(-0.08, -0.01, -0.08)
	match shape:
		"pinch":
			j[9] = Vector3(-0.034, -0.018, -0.147)
			j[10] = Vector3(-0.035, -0.035, -0.135)
			thumb = j[10] + Vector3(-0.012, 0.0, 0.0)
		"middle":
			j[14] = Vector3(-0.005, -0.025, -0.145)
			j[15] = Vector3(-0.01, -0.045, -0.13)
			thumb = j[15] + Vector3(0.0, -0.012, 0.0)
		"fist":
			thumb = Vector3(-0.02, -0.06, -0.08)
	j[2] = Vector3(-0.03, -0.005, -0.03)
	j[3] = j[2].lerp(thumb, 0.4)
	j[4] = j[2].lerp(thumb, 0.75)
	j[5] = thumb
	if side == 0:
		for i: int in j.size():
			j[i].x = -j[i].x
	return j


## Shows the hand with its joints moved by `at` (tracking space).
func show(shape: String, at: Transform3D) -> void:
	var j := joints(shape)
	for i: int in j.size():
		tracker.set_hand_joint_flags(i, XRHandTracker.HAND_JOINT_FLAG_POSITION_VALID | XRHandTracker.HAND_JOINT_FLAG_POSITION_TRACKED)
		tracker.set_hand_joint_transform(i, Transform3D(Basis.IDENTITY, at * j[i]))
	tracker.hand_tracking_source = XRHandTracker.HAND_TRACKING_SOURCE_UNOBSTRUCTED
	tracker.has_tracking_data = true


## The shoulder hand_gesture.rs assumes for a head at `head`.
func shoulder(head: Transform3D) -> Vector3:
	var ahead := Vector3(-head.basis.z.x, 0.0, -head.basis.z.z).normalized()
	return head.origin + Vector3.DOWN * 0.20 + ahead.cross(Vector3.UP) * (0.17 if side == 1 else -0.17)


## Points at `target`: knuckle and hand both on the line from the shoulder.
func point_at(shape: String, target: Vector3, head: Transform3D, reach: float = 0.4) -> void:
	var from: Vector3 = shoulder(head)
	var dir: Vector3 = (target - from).normalized()
	var turn := Basis.looking_at(dir, Vector3.UP if absf(dir.y) < 0.99 else Vector3.BACK)
	show(shape, Transform3D(turn, from + dir * reach - turn * joints("open")[7]))


## Puts the index fingertip at `at`, pointing along `dir`.
func finger_at(at: Vector3, dir: Vector3) -> void:
	var turn := Basis.looking_at(dir, Vector3.UP)
	show("point", Transform3D(turn, at - turn * joints("point")[10]))


## Raises the open palm to a face at `head`.
func palm_to_face(shape: String, head: Transform3D) -> void:
	var yaw := Basis(Vector3.UP, atan2(head.basis.z.x, head.basis.z.z))
	var turn := yaw * Basis(Vector3.UP, PI) * Basis(Vector3.RIGHT, PI * 0.5)
	show(shape, Transform3D(turn, head.origin - head.basis.z * 0.4 - Vector3(0.0, 0.1, 0.0)))
