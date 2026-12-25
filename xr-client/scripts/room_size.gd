extends RefCounted
## Used via `const RoomSize := preload("res://scripts/room_size.gd")`.
##
## The size of the room one stands in after Enter, and everything that follows from it
## (ADR-2271). The width is one stored setting in metres; its range, step and default come from
## `data/headset_fields.json`, which the Rust definition (`headset_config::FIELDS`) emits and the
## desktop loads too. Whatever has to keep up with the room is worked out here, from the
## room's own metres, and nowhere else.

const DOC_PATH := "res://data/headset_fields.json"
const KEY := "roomWidthM"

## A room is half as high as it is wide.
const HEIGHT_OF_WIDTH := 0.5
## The middle of a room is never higher than this above the floor, so that a room higher than
## twice this has the wearer's head near its middle and part of the graph below the floor.
const MIDDLE_MAX_M := 1.5
## A box that has become a portal has its own size round a room this wide, and grows with a wider
## one: at the far side of a large room it would otherwise be a speck.
const PORTAL_ROOM_WIDTH_M := 6.0
## How small and how large both grips can make a room, as metres of width: a model on a table,
## and past the far side of anything.
const HAND_MIN_WIDTH_M := 0.3
const HAND_MAX_WIDTH_M := 300.0
## How far a ray reaches at least (== interaction.rs MAX_RAY_DISTANCE_M).
const RAY_M := 30.0
## Half the side of the room frame that poses are sent for (== pose_pacer.rs ROOM_HALF_EXTENT_M).
const SHARED_HALF_M := 49.5
## How far off a held node may stay at least.
const HOLD_M := 6.0

static var _row: Dictionary = {}


## {min, max, step, default, label, description, unit} of the setting.
static func field() -> Dictionary:
	if _row.is_empty():
		var doc: Variant = JSON.parse_string(FileAccess.get_file_as_string(DOC_PATH))
		for r: Dictionary in doc["fields"]:
			if r["key"] == KEY:
				_row = r
	return _row


static func default_width() -> float:
	return float(field()["default"])


## `v` when it is a number the setting can hold, else 0.
static func usable(v: Variant) -> float:
	if typeof(v) != TYPE_FLOAT and typeof(v) != TYPE_INT:
		return 0.0
	var w := float(v)
	return w if w >= float(field()["min"]) and w <= float(field()["max"]) else 0.0


## The width in a GET /api/settings/visual body, 0 when none is stored or it cannot be used.
static func in_visual(body: Variant) -> float:
	if typeof(body) != TYPE_DICTIONARY or typeof(body.get("headset")) != TYPE_DICTIONARY:
		return 0.0
	return usable(body["headset"].get(KEY))


## One press of −/+ from `width`, on the setting's steps and inside its range.
static func stepped(width: float, dir: int) -> float:
	var lo := float(field()["min"])
	var step := float(field()["step"])
	var n := (width - lo) / step
	n = floorf(n + 1.0 + 1.0e-6) if dir > 0 else ceilf(n - 1.0 - 1.0e-6)
	return clampf(lo + n * step, lo, float(field()["max"]))


## Whether the others in the room get to see somebody whose head is at `head` in the room frame.
static func is_shared(head: Vector3) -> bool:
	return head.abs()[head.abs().max_axis_index()] <= SHARED_HALF_M


static func words(width: float) -> String:
	return "%s %s" % [str(snappedf(width, 0.1)).trim_suffix(".0"), field()["unit"]]


## Full extents of a room `width` metres wide.
static func bounds(width: float) -> Vector3:
	return Vector3(width, width * HEIGHT_OF_WIDTH, width)


## Height of the middle of a room of extents `room` above the floor.
static func middle(room: Vector3) -> float:
	return minf(room.y * 0.5, MIDDLE_MAX_M)


## How much larger than its own size a box is drawn as a portal of `room`.
static func portal_scale(room: Vector3) -> float:
	return maxf(1.0, room.x / PORTAL_ROOM_WIDTH_M)


## (smallest, largest) scale both grips can give `room`.
static func hand_limits(room: Vector3) -> Vector2:
	return Vector2(HAND_MIN_WIDTH_M, HAND_MAX_WIDTH_M) / room.x


## How far a ray reaches when the far corner of the room is `corner` metres off: to there, and
## so also from the middle to the portals.
static func ray_reach(corner: float) -> float:
	return maxf(RAY_M, corner)


## How far off a node in hand may stay.
static func hold_reach(corner: float) -> float:
	return maxf(HOLD_M, corner)
