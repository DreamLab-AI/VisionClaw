extends RefCounted

## Turning and teleporting with a thumbstick, to match what bare hands do (ADR-2246): the
## right stick sideways turns by one step, forward aims at the floor and letting go moves
## there. The left stick flies, as both did. Only for controllers whose `primary` input is a
## thumbstick: a finger resting on a Vive trackpad reads as a push, and must not turn anybody.

const THUMBSTICKS: Array[String] = [
	"/interaction_profiles/oculus/touch_controller",
	"/interaction_profiles/bytedance/pico4_controller",
	"/interaction_profiles/valve/index_controller",
	"/interaction_profiles/hp/mixed_reality_controller",
	"/interaction_profiles/microsoft/motion_controller",
	"/interaction_profiles/samsung/odyssey_controller",
	"/interaction_profiles/htc/vive_cosmos_controller",
	"/interaction_profiles/htc/vive_focus3_controller",
]
const PUSH: float = 0.7
const REST: float = 0.35
const RoomSize := preload("res://scripts/room_size.gd")
## The least a ray falls, as part of its length, to mean the floor (== hand_gesture.rs LEAST_FALL).
const LEAST_FALL: float = 0.05
## The floor point aimed at, or not finite.
var target := Vector3.INF
# "", "turn" or "aim": what this push is for, until the stick rests again.
var _use: String = ""


## Whether this controller turns and teleports instead of flying.
static func has_stick(controller: XRController3D) -> bool:
	var t := XRServer.get_tracker(controller.tracker) as XRPositionalTracker
	return t != null and t.profile in THUMBSTICKS


## One frame. `aim` is the controller in the world, `floor_y` the floor's height. Returns
## {turn: steps to the right} or {go: floor point} on the frame something happens, else {}.
## A teleport goes at most `reach` metres.
func step(stick: Vector2, aim: Transform3D, floor_y: float, reach: float) -> Dictionary:
	if stick.length() < REST:
		var to: Vector3 = target
		stop()
		return {"go": to} if to.is_finite() else {}
	if _use == "" and stick.length() >= PUSH:
		if absf(stick.x) > absf(stick.y):
			_use = "turn"
			return {"turn": 1 if stick.x > 0.0 else -1}
		_use = "aim" if stick.y > 0.0 else "none"
	if _use == "aim":
		target = _floor_point(aim, floor_y, reach)
	return {}


func stop() -> void:
	_use = ""
	target = Vector3.INF


## The stick is not the wearer's to travel with just now. A push that goes on past this does
## nothing until the stick has rested.
func hold(stick: Vector2) -> void:
	stop()
	if stick.length() >= REST:
		_use = "none"


# A ray too flat to aim with meets no floor, however near: a wand held low, say. The further one may
# go, the flatter it may be, as the same height is a smaller angle there.
static func _floor_point(aim: Transform3D, floor_y: float, reach: float) -> Vector3:
	var dir: Vector3 = -aim.basis.z.normalized()
	if dir.y > -LEAST_FALL * minf(1.0, RoomSize.HOP_M / reach) or aim.origin.y <= floor_y:
		return Vector3.INF
	var at: Vector3 = aim.origin + dir * ((floor_y - aim.origin.y) / dir.y)
	return at if Vector2(at.x - aim.origin.x, at.z - aim.origin.z).length() <= reach else Vector3.INF
