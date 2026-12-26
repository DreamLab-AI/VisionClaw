extends RefCounted

# A second press (scripts/second_press.gd) whose clock and drawn frames stand still until a test
# moves them, so that how fast this machine is decides nothing. `of` may be asked at any time,
# also between two presses.

const SecondPress := preload("res://scripts/second_press.gd")

var ms: int = Time.get_ticks_msec()
var frames: int = Engine.get_frames_drawn()
var _press: Timer


static func of(press: Timer) -> RefCounted:
	if not press.has_meta(&"held"):
		var held: RefCounted = load("res://tests/unit/held_press.gd").new()
		held._press = press
		press.clock_ms = func() -> int: return held.ms
		press.frames_drawn = func() -> int: return held.frames
		press.set_meta(&"held", held)
	return press.get_meta(&"held")


func draw(count: int = SecondPress.SEEN_FRAMES) -> void:
	for i: int in count:
		frames += 1
		_press._process(0.0)


# The words are seen, and then the time goes by.
func seen(for_ms: int = SecondPress.MIN_GAP_MS) -> void:
	draw()
	ms += for_ms
