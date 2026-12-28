extends "res://addons/gut/test.gd"

# Room for the agents' badges (scripts/badge_room.gd, ADR-2268).

const BadgeRoom := preload("res://scripts/badge_room.gd")
const EYE := Vector3(0.0, 1.6, 0.0)
const STEP := 1.0 / 8.0

var room: BadgeRoom


func before_each() -> void:
	room = BadgeRoom.new()


func _ask(id: String, at: Vector3, first: int = 0) -> BadgeRoom.Ask:
	var ask := BadgeRoom.Ask.new()
	ask.id = id
	ask.at = at
	ask.letter = 0.035
	ask.name_wide = 0.26
	ask.full_wide = 0.36
	ask.lines = 2
	ask.first = first
	return ask


func _settle(asks: Array[BadgeRoom.Ask], times: int = 1, taken: Array[Vector4] = []) -> void:
	for i: int in times:
		room.settle(asks, EYE, taken, STEP)


# The box a badge is drawn in once it has moved there, without any margin.
func _drawn(ask: BadgeRoom.Ask) -> Vector4:
	return BadgeRoom._box_at(ask, room.place_of(ask.id).choice, 0.0)


func _assert_apart(asks: Array[BadgeRoom.Ask], taken: Array[Vector4] = []) -> void:
	var boxes: Array[Vector4] = taken.duplicate()
	for ask: BadgeRoom.Ask in asks:
		if room.place_of(ask.id).mode() != BadgeRoom.OUT:
			for other: Vector4 in boxes:
				assert_eq(BadgeRoom.overlap(_drawn(ask), other), 0.0, "%s is clear" % ask.id)
			boxes.append(_drawn(ask))


func test_a_badge_alone_shows_everything_where_it_stands() -> void:
	_settle([_ask("a", Vector3(0, 1.6, -2))])
	assert_eq(room.place_of("a").mode(), BadgeRoom.FULL)
	assert_eq(room.place_of("a").lift, 0.0)
	assert_null(room.place_of("b"))


func test_a_crowd_never_overlaps_and_every_badge_is_shown_or_counted() -> void:
	var rng := RandomNumberGenerator.new()
	rng.seed = 3
	for n: int in [3, 10, 20]:
		room = BadgeRoom.new()
		var asks: Array[BadgeRoom.Ask] = []
		for i: int in n:
			asks.append(_ask("a%d" % i, EYE + Vector3(rng.randf_range(-0.4, 0.4), rng.randf_range(-0.2, 0.2), -rng.randf_range(0.8, 2.0))))
		var taken: Array[Vector4] = [BadgeRoom.box_of(EYE, EYE + Vector3(0, 0, -1), 0.3, 0.05)]
		_settle(asks, 1, taken)
		_assert_apart(asks, taken)
		var shown: int = 0
		var counted: int = 0
		for ask: BadgeRoom.Ask in asks:
			var place: BadgeRoom.Place = room.place_of(ask.id)
			shown += int(place.mode() != BadgeRoom.OUT)
			counted += place.more
		assert_gt(shown, 1)
		assert_lte(shown + counted, n)
		if shown < n:
			assert_gt(counted, 0, "%d left out" % (n - shown))


# Leaving out what is out of reach may not change what is free, straight behind the wearer included.
func test_only_boxes_that_no_place_could_touch_are_left_out() -> void:
	var rng := RandomNumberGenerator.new()
	rng.seed = 5
	var kept: int = 0
	for n: int in 60:
		var ask: BadgeRoom.Ask = _ask("a", EYE + Vector3(rng.randf_range(-0.5, 0.5), rng.randf_range(-0.6, 0.6), 1.0 if n % 2 == 0 else -1.0), n % 3)
		_settle([ask])
		var boxes: Array[Vector4] = []
		for i: int in 40:
			var off := Vector3(rng.randfn(), rng.randfn(), rng.randfn()) * 0.5
			boxes.append(BadgeRoom.box_of(EYE, ask.at + off, 0.3, 0.05))
		var near: Array[Vector4] = BadgeRoom._in_reach(ask, boxes)
		kept += near.size()
		for choice: int in (BadgeRoom.NONE if ask.first > 0 else BadgeRoom.COMMON):
			for margin: float in [0.0, BadgeRoom.MARGIN]:
				assert_eq(BadgeRoom._is_free(ask, near, choice, margin), BadgeRoom._is_free(ask, boxes, choice, margin))
	assert_between(kept, 1, 60 * 30, "and some are left out")


func test_the_nearest_goes_first_and_the_one_pointed_at_before_it() -> void:
	var near: BadgeRoom.Ask = _ask("near", EYE + Vector3(0, 0, -1.0))
	var far: BadgeRoom.Ask = _ask("far", EYE + Vector3(0, 0, -1.5))
	_settle([far, near])
	assert_eq(room.place_of("near").choice, 0)
	assert_ne(room.place_of("far").choice, 0)
	far.first = 3
	_settle([far, near], int(BadgeRoom.BETTER_AFTER_SEC / STEP) + 1)
	assert_eq(room.place_of("far").choice, 0)
	assert_ne(room.place_of("near").choice, 0)


# People's names count nothing, so a badge left out because of one is gone without a word. An agent
# that waits for its user must not be.
func test_a_badge_that_goes_first_is_never_lost_behind_peoples_names() -> void:
	var at: Vector3 = EYE + Vector3(0, 0, -1.2)
	var waits: BadgeRoom.Ask = _ask("waits", at, 2)
	for tall: float in [0.1, 0.4, 0.7]:
		room = BadgeRoom.new()
		var names: Array[Vector4] = [BadgeRoom.box_of(EYE, at, 0.5, tall)]
		_settle([waits], 1, names)
		assert_ne(room.place_of("waits").mode(), BadgeRoom.OUT, "a name of %.1f m" % tall)
		_assert_apart([waits], names)
		var was: int = room.place_of("waits").choice
		_settle([waits], 20, names)
		assert_eq(room.place_of("waits").choice, was, "and it holds still")
	# Names wherever it could go: over one of them is better than nowhere.
	room = BadgeRoom.new()
	var wall: Array[Vector4] = [BadgeRoom.box_of(EYE, at, 3.0, 3.0)]
	_settle([waits], 3, wall)
	assert_eq(room.place_of("waits").mode(), BadgeRoom.NAME)
	# It has been answered: now it is a badge like any other.
	waits.first = 0
	_settle([waits], 1, wall)
	assert_eq(room.place_of("waits").mode(), BadgeRoom.OUT)


func test_of_many_that_go_first_each_is_shown_or_counted() -> void:
	var asks: Array[BadgeRoom.Ask] = []
	for i: int in 20:
		asks.append(_ask("a%d" % i, EYE + Vector3(0.002 * i, 0, -1.0 - 0.01 * i), 2))
	var names: Array[Vector4] = [BadgeRoom.box_of(EYE, EYE + Vector3(0, 0, -1), 0.5, 0.1)]
	_settle(asks, 5, names)
	var said: int = 0
	for ask: BadgeRoom.Ask in asks:
		said += int(room.place_of(ask.id).mode() != BadgeRoom.OUT) + room.place_of(ask.id).more
	assert_eq(said, 20)


func test_two_at_like_distances_do_not_take_turns() -> void:
	var a: BadgeRoom.Ask = _ask("a", Vector3.ZERO)
	var b: BadgeRoom.Ask = _ask("b", Vector3.ZERO)
	var seen: Array = []
	for i: int in 60:
		var sway: float = 0.03 * sin(i * 0.7)
		a.at = EYE + Vector3(0.02, 0, -1.2 + sway)
		b.at = EYE + Vector3(-0.02, 0, -1.2 - sway)
		_settle([a, b])
		var now: Array = [room.place_of("a").choice, room.place_of("b").choice]
		if seen.is_empty() or seen[-1] != now:
			seen.append(now)
	assert_eq(seen.size(), 1, str(seen))


func test_a_badge_comes_back_only_when_its_place_has_been_free_a_while() -> void:
	var near: BadgeRoom.Ask = _ask("near", EYE + Vector3(0, 0, -1.0))
	var far: BadgeRoom.Ask = _ask("far", EYE + Vector3(0, 0, -1.5))
	_settle([near, far])
	var moved: int = room.place_of("far").choice
	near.at.x = 2.0
	_settle([near, far], 3)
	assert_eq(room.place_of("far").choice, moved, "not yet")
	_settle([near, far], int(BadgeRoom.BETTER_AFTER_SEC / STEP) + 1)
	assert_eq(room.place_of("far").choice, 0)


func test_a_badge_glides_to_its_place() -> void:
	var near: BadgeRoom.Ask = _ask("near", EYE + Vector3(0.5, 0, -1.0))
	var far: BadgeRoom.Ask = _ask("far", EYE + Vector3(0, 0, -1.5))
	_settle([near, far])
	near.at.x = 0.0
	_settle([near, far])
	var place: BadgeRoom.Place = room.place_of("far")
	assert_gt(place.goal, 0.0)
	assert_eq(place.lift, 0.0, "where it was")
	room.glide(0.05)
	assert_between(place.lift, 0.01 * place.goal, 0.9 * place.goal)
	for i: int in 30:
		room.glide(0.05)
	assert_almost_eq(place.lift, place.goal, 0.001)


func test_behind_the_wearer_is_not_in_front() -> void:
	# Either side of straight behind, where the angle jumps from one end to the other.
	var a := BadgeRoom.box_of(EYE, EYE + Vector3(0.01, 0, 1), 0.3, 0.05)
	assert_gt(BadgeRoom.overlap(a, BadgeRoom.box_of(EYE, EYE + Vector3(-0.01, 0, 1), 0.3, 0.05)), 0.0)
	assert_eq(BadgeRoom.overlap(a, BadgeRoom.box_of(EYE, EYE + Vector3(0, 0, -1), 0.3, 0.05)), 0.0)


# What it costs, with twenty agents close together: printed, and held to a loose limit.
func test_twenty_badges_are_placed_in_little_time() -> void:
	var asks: Array[BadgeRoom.Ask] = []
	for i: int in 20:
		asks.append(_ask("a%d" % i, EYE + Vector3(0.05 * (i % 7), 0.04 * (i % 3), -1.0 - 0.05 * i)))
	var t0: int = Time.get_ticks_usec()
	_settle(asks, 50)
	var each_ms: float = (Time.get_ticks_usec() - t0) / 50000.0
	gut.p("placing 20 badges: %.2f ms" % each_ms)
	assert_lt(each_ms, 20.0)


# ADR-2268 decision 6 holds for every badge: one that is pointed at, looked at or selected keeps
# its place too, and goes to a better one only when that has been free for a while.
func test_a_marked_badge_waits_as_long_for_a_better_place() -> void:
	var near: BadgeRoom.Ask = _ask("near", EYE + Vector3(0, 0, -1.0))
	var far: BadgeRoom.Ask = _ask("far", EYE + Vector3(0, 0, -1.5))
	_settle([near, far])
	var moved: int = room.place_of("far").choice
	far.first = 4
	_settle([near, far])
	assert_eq(room.place_of("far").choice, moved, "pointing at it does not make it jump")
	assert_true(room.place_of("far").front, "it is in front at once")
