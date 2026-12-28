extends RefCounted
## Used via `const BadgeRoom := preload("res://scripts/badge_room.gd")`.

## Finds room for the agents' badges, so that none lies on another or on a person's name
## (ADR-2268). The one pointed at, looked at or selected comes first, then the nearest. A badge
## whose place is taken moves up, then is cut to the name, and when there is no room for that
## either it is left out, and the badge in its way counts it ("+2"). A person's name counts nothing,
## so a badge that goes first, such as that of an agent that waits for its user, is never left out
## because of one: it moves further up, and at worst lies over something.
##
## Places are worked out as directions from the eye in the room's own frame, so turning the head
## changes nothing. A badge keeps the place it has while that is free, and goes back to a better
## one only after the better one has been free for a while.

const TextBatch := preload("res://scripts/text_batch.gd")

enum { FULL, NAME, OUT }
## What is tried, in this order: how much of the text, and how many steps up.
const CHOICES: Array[Vector2i] = [
	Vector2i(FULL, 0), Vector2i(FULL, 1), Vector2i(FULL, 2), Vector2i(NAME, 0), Vector2i(NAME, 1),
	Vector2i(NAME, 2), Vector2i(NAME, 3),
	Vector2i(NAME, 4), Vector2i(NAME, 5), Vector2i(NAME, 6), Vector2i(NAME, 7), Vector2i(NAME, 8),
]
const COMMON := 7                       # so many are tried for every badge, the rest for one that goes first
const NONE := 12                        # the choice of a badge that is left out
const FIRST_NAME := 3                   # the first choice that is the name alone
## Clear space round a badge that looks for a place, as a share of its letters' height. One that
## has its place may lose this much before it leaves it.
const MARGIN := 0.35
## How long a better place must have been free.
const BETTER_AFTER_SEC := 0.6
## A badge on show counts as this much nearer than it is, so two at like distances do not take
## turns.
const HOLD := 0.85
## A badge moves up or down in about this time.
const MOVE_SEC := 0.25
## Height of a line of text as a share of its letters' height.
const LINE := 1.4
## One step up in the same measure: a little over a line, so that the second step clears a badge of
## two lines and its margin.
const RISE := 1.55


## A badge that wants a place.
class Ask:
	var id: Variant = null
	var at := Vector3.ZERO              # where it stands if nothing is in the way
	var letter: float = 0.0             # height of its letters, in metres
	var full_wide: float = 0.0          # the longest line of the whole text, in metres
	var name_wide: float = 0.0          # the name alone
	var lines: int = 1                  # in the whole text
	var first: int = 0                  # above 0 for one that goes before nearer ones
	# Worked out by `settle`:
	var rank: float = 0.0
	var near: float = 1.0
	var toward := Vector2.ZERO          # yaw and pitch
	var full_size: float = 0.0          # height of a letter as drawn
	var name_size: float = 0.0
	var per_yaw: float = 1.0            # radians of yaw that a metre across takes, there


## Where a badge goes.
class Place:
	var choice: int = NONE
	var lift: float = 0.0               # metres up from `at`, as it is now
	var goal: float = 0.0               # and as it will be
	var more: int = 0                   # badges left out that it stands for
	var front: bool = false             # one that goes before the others: nothing may hide it
	var waited: float = 0.0             # how long a better choice has been free

	func mode() -> int:
		return CHOICES[choice].x if choice != NONE else OUT


var _places := {}                       # id -> Place


## The direction and half size of a text of `wide` by `tall` metres at `at`: yaw, pitch, half
## width and half height, in radians.
static func box_of(eye: Vector3, at: Vector3, wide: float, tall: float) -> Vector4:
	var to: Vector3 = at - eye
	var near: float = maxf(to.length(), 0.05)
	var pitch: float = asin(clampf(to.y / near, -1.0, 1.0))
	return Vector4(atan2(to.x, -to.z), pitch, wide * 0.5 * _per_yaw(pitch, near), tall * 0.5 / near)


# A degree of yaw is less of the view when looking up or down.
static func _per_yaw(pitch: float, near: float) -> float:
	return 1.0 / (near * maxf(cos(pitch), 0.2))


## How much of each other two boxes cover, 0 when they do not touch.
static func overlap(a: Vector4, b: Vector4) -> float:
	var y: float = a.w + b.w - absf(a.y - b.y)
	if y <= 0.0:
		return 0.0
	var x: float = a.z + b.z - absf(wrapf(a.x - b.x, -PI, PI))
	return x * y if x > 0.0 else 0.0


## The place of `id`, or null.
func place_of(id: Variant) -> Place:
	return _places.get(id)


## Moves every badge on towards its place.
func glide(delta: float) -> void:
	var left: float = exp(-3.0 * delta / MOVE_SEC)
	for place: Place in _places.values():
		place.lift = lerpf(place.goal, place.lift, left)


## Finds a place for each of `asks`; those not among them are forgotten. `taken` are boxes
## (box_of) that nothing may cover, and `delta` is the time since the last call.
func settle(asks: Array[Ask], eye: Vector3, taken: Array[Vector4], delta: float) -> void:
	var kept := {}
	for ask: Ask in asks:
		var place: Place = _places.get(ask.id)
		kept[ask.id] = place
		var to: Vector3 = ask.at - eye
		ask.near = maxf(to.length(), 0.05)
		ask.toward = Vector2(atan2(to.x, -to.z), asin(clampf(to.y / ask.near, -1.0, 1.0)))
		ask.per_yaw = _per_yaw(ask.toward.y, ask.near)
		ask.full_size = ask.letter * TextBatch.near_scale(ask.letter, ask.full_wide, ask.near)
		ask.name_size = ask.letter * TextBatch.near_scale(ask.letter, ask.name_wide, ask.near)
		ask.rank = ask.near * (HOLD if place != null and place.choice != NONE else 1.0) - 1.0e4 * ask.first
	_places = kept
	var order: Array[Ask] = asks.duplicate()
	order.sort_custom(func(a: Ask, b: Ask) -> bool: return a.rank < b.rank)

	var boxes: Array[Vector4] = taken.duplicate()
	var owners: Array[Place] = []
	owners.resize(taken.size())
	var out: Array[Ask] = []
	for ask: Ask in order:
		var place: Place = _places[ask.id]
		var fresh: bool = place == null
		if fresh:
			place = Place.new()
			_places[ask.id] = place
		place.more = 0
		place.front = ask.first > 0
		var was: int = place.choice
		_choose(ask, place, _in_reach(ask, boxes), delta, fresh)
		if place.choice == NONE:
			out.append(ask)
			continue
		boxes.append(_box_at(ask, place.choice, 0.0))
		owners.append(place)
		place.goal = _lift(ask, place.choice)
		if was == NONE:
			place.lift = place.goal
	for ask: Ask in out:
		if not _count_with(ask, boxes, owners) and ask.first > 0:
			var place: Place = _places[ask.id]
			place.choice = NONE - 1
			place.goal = _lift(ask, place.choice)
			boxes.append(_box_at(ask, place.choice, 0.0))
			owners.append(place)


# Those of `boxes` that one of the places for this badge could touch: in a crowd few of them, and
# each place tried is held against them all.
static func _in_reach(ask: Ask, boxes: Array[Vector4]) -> Array[Vector4]:
	var whole: Vector4 = _box_at(ask, 0, MARGIN)
	var name_low: Vector4 = _box_at(ask, FIRST_NAME, MARGIN)
	var top: Vector4 = _box_at(ask, (NONE if ask.first > 0 else COMMON) - 1, MARGIN)
	var full_top: Vector4 = _box_at(ask, FIRST_NAME - 1, MARGIN)
	var low: float = minf(whole.y - whole.w, name_low.y - name_low.w)
	var high: float = maxf(top.y + top.w, full_top.y + full_top.w)
	var side: float = maxf(whole.z, name_low.z)
	var out: Array[Vector4] = []
	for box: Vector4 in boxes:
		if box.y + box.w > low and box.y - box.w < high and absf(wrapf(ask.toward.x - box.x, -PI, PI)) < side + box.z:
			out.append(box)
	return out


func _choose(ask: Ask, place: Place, boxes: Array[Vector4], delta: float, fresh: bool) -> void:
	var best: int = NONE
	var most: int = NONE if ask.first > 0 else COMMON
	for choice: int in most:
		if _is_free(ask, boxes, choice, MARGIN):
			best = choice
			break
	var stays: bool = not fresh and (place.choice == NONE or (place.choice < most and _is_free(ask, boxes, place.choice, 0.0)))
	if best < place.choice:
		place.waited += delta
		# Every badge that has a place keeps it that long, the marked ones too. One that was left
		# out and now goes first is shown at once.
		if stays and (ask.first == 0 or place.choice != NONE) and place.waited < BETTER_AFTER_SEC:
			return
	else:
		place.waited = 0.0
		if stays:
			return
	place.waited = 0.0
	place.choice = best


# The badge that covers most of where this one would be stands for it. False when none does.
func _count_with(ask: Ask, boxes: Array[Vector4], owners: Array[Place]) -> bool:
	var most: float = 0.0
	var by: Place = null
	var mine: Array[Vector4] = []
	for choice: int in range(FIRST_NAME, COMMON):
		mine.append(_box_at(ask, choice, MARGIN))
	# They are alike but for their height, the first the lowest.
	var middle: float = (mine[0].y + mine[-1].y) * 0.5
	var half: float = (mine[-1].y - mine[0].y) * 0.5 + mine[0].w
	for i: int in boxes.size():
		var box: Vector4 = boxes[i]
		if absf(middle - box.y) >= half + box.w or owners[i] == null or absf(wrapf(mine[0].x - box.x, -PI, PI)) >= mine[0].z + box.z:
			continue
		for place: Vector4 in mine:
			var over: float = overlap(place, box)
			if over > most:
				most = over
				by = owners[i]
	if by != null:
		by.more += 1
	return by != null


static func _is_free(ask: Ask, boxes: Array[Vector4], choice: int, margin: float) -> bool:
	var mine: Vector4 = _box_at(ask, choice, margin)
	for box: Vector4 in boxes:
		# Most are above or below, which is all there is to say of them.
		if absf(mine.y - box.y) < mine.w + box.w and overlap(mine, box) > 0.0:
			return false
	return true


static func _lift(ask: Ask, choice: int) -> float:
	var c: Vector2i = CHOICES[choice]
	return c.y * RISE * (ask.full_size if c.x == FULL else ask.name_size)


static func _box_at(ask: Ask, choice: int, margin: float) -> Vector4:
	var c: Vector2i = CHOICES[choice]
	var size: float = ask.name_size
	var wide: float = ask.name_wide
	var lines: int = 1
	if c.x == FULL:
		size = ask.full_size
		wide = ask.full_wide
		lines = ask.lines
	# The same rise as `_lift`. One badge asks this for every place it tries.
	return Vector4(ask.toward.x, ask.toward.y + c.y * RISE * size / ask.near,
		(wide / ask.letter + margin) * size * 0.5 * ask.per_yaw,
		(lines * LINE + margin * 0.5) * size * 0.5 / ask.near)
