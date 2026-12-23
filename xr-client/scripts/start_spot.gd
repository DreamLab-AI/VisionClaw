extends RefCounted
## Where a person who has just joined a room begins, so that nobody begins inside somebody else.
## Used via `preload`. The scene drives it (`graph_scene.gd`, "starting spots").
##
## It is decided on this headset alone, from what the room already tells it. The server lets people
## in one at a time, and `joined` lists those who came before; they have the first choice. So a
## newcomer sends no pose until it has settled, waits for a first pose from each of those before it,
## and then takes the first spot clear of them all. Two who join at the same moment differ in that one
## of them is on the other's list. Somebody on the list who says nothing (a client without a body, or
## one that has stalled) is waited for only so long, and then one free spot is left for each of them.
##
## It happens once for a room and only while the user has not moved the rig themself.

const VolumeArrangement := preload("res://scripts/volume_arrangement.gd")

enum State { IDLE, WAITING, SETTLED }

## Heads nearer than this are too near: it is where avatar.gd begins to fade a head.
const CLEAR_M: float = 0.9
## The longest wait for the first person on the list, and what each further one adds, so that people
## who are waiting for the same silent member settle one after the other.
const WAIT_SEC: float = 1.0
const WAIT_EACH_SEC: float = 0.2
const WAIT_MAX_SEC: float = 4.0
## More than a room holds (32).
const SPOTS: int = 48

var state: State = State.IDLE
var _awaited: Dictionary = {}
var _waited: float = 0.0
var _limit: float = 0.0


## The room as it was when it let this headset in: the ids of everybody already there.
func begin(before: Array) -> void:
	if state != State.IDLE:
		return
	state = State.WAITING
	_waited = 0.0
	_awaited.clear()
	for id: String in before:
		_awaited[id] = true
	_limit = minf(WAIT_SEC + WAIT_EACH_SEC * before.size(), WAIT_MAX_SEC)


## `id` has said where they are, or has left.
func no_longer_awaited(id: String) -> void:
	_awaited.erase(id)


## The session ended before a spot was taken: the next one decides.
func interrupted() -> void:
	if state == State.WAITING:
		state = State.IDLE


func settle() -> void:
	state = State.SETTLED
	_awaited.clear()


## Another room, with other people in it.
func start_over() -> void:
	state = State.IDLE


func tick(delta: float) -> void:
	if state == State.WAITING:
		_waited += delta


func is_ready() -> bool:
	return state == State.WAITING and (_awaited.is_empty() or _waited >= _limit)


## Seconds past the longest wait.
func overdue() -> float:
	return _waited - _limit


func silent() -> int:
	return _awaited.size()


## The spot to take, or -1 to stay at `here`: only if that is clear and nobody is unaccounted for.
static func choose(here: Vector3, people: PackedVector3Array, silent_people: int) -> int:
	if silent_people == 0 and _is_clear(here, people):
		return -1
	var to_leave: int = silent_people
	for i: int in SPOTS:
		if not _is_clear(spot(i), people):
			continue
		if to_leave == 0:
			return i
		to_leave -= 1
	return -1


## Spot `i` in the room frame, on the floor: the ring's centre, one to each side of it, and then rows
## behind, each offset from the one in front so that people look between heads.
static func spot(i: int) -> Vector3:
	if i == 0:
		return Vector3.ZERO
	if i <= 2:
		return Vector3(-1.05 if i == 1 else 1.05, 0.0, 0.35)
	var row: int = (i - 3) / 4
	var place: int = (i - 3) % 4
	# -0.55, 0.55, -1.65, 1.65: the middle first. Every other row is moved half a place along.
	var x: float = (0.55 + 1.1 * (place / 2)) * (-1.0 if place % 2 == 0 else 1.0)
	return Vector3(x + (0.55 if row % 2 == 1 else 0.0), 0.0, 1.3 + 1.0 * row)


## The turn about +Y that faces the graph from `at`: the middle of the ring's three boxes.
static func facing(at: Vector3) -> float:
	var middle := Vector3.ZERO
	for yaw: float in VolumeArrangement.DEFAULT_YAWS.values():
		middle += VolumeArrangement.ring_transform(yaw).origin
	middle /= VolumeArrangement.DEFAULT_YAWS.size()
	return atan2(at.x - middle.x, at.z - middle.z)


## Where the rig goes for the head to be over `at` and the rig to face the graph. `head` is the
## camera's place in the rig. The height stays as it is.
static func rig_at(at: Vector3, head: Vector3, height: float) -> Transform3D:
	var turn := Basis(Vector3.UP, facing(at))
	var offset: Vector3 = turn * Vector3(head.x, 0.0, head.z)
	return Transform3D(turn, Vector3(at.x - offset.x, height, at.z - offset.z))


static func _is_clear(at: Vector3, people: PackedVector3Array) -> bool:
	for p: Vector3 in people:
		if Vector2(p.x - at.x, p.z - at.z).length() < CLEAR_M:
			return false
	return true
