extends Timer
## Used via `const SecondPress := preload("res://scripts/second_press.gd")`.
##
## The second of two presses, for what acts for everybody or cannot be taken back (ADR-2033,
## ADR-2263). A button fires the moment the trigger is pulled, so a slipped ray cannot slide off to
## cancel: the first press only changes the words, and the second must come from somebody who has
## had them before their eyes. So the gap does not count from the press, but from when the new words
## have been drawn for some frames: a picture that stands still after the first press gives nobody
## time to read. A press sooner than that starts the gap again, so that no run of quick presses, or
## one trigger that bounces, adds up.

## Longer than a double-click may take (graph_scene.gd DOUBLE_CLICK_SEC).
const MIN_GAP_MS: int = 600
## The first press is forgotten after this.
const LAPSE_SEC: float = 6.0
## Drawn frames until the words are in the lenses: the one that draws the panel, and those that
## the graphics card and the headset's compositor may still hold.
const SEEN_FRAMES: int = 3

## What is said of a press that came too early to count: it is never ignored without a word.
const TOO_SOON: String = "Too soon. Read the words, then press again."

## The same on a button of the node menu, which has no line of its own to say it on.
const TOO_SOON_SHORT: String = "— too soon"

## A second press came before the words had been read, and did not count.
signal too_soon()

## The first press no longer waits for a second: it has come, or it is forgotten.
signal forgotten()

## What was pressed first and waits, or null.
var what: Variant = null
## A test hands in its own.
var clock_ms: Callable = Time.get_ticks_msec
var frames_drawn: Callable = Engine.get_frames_drawn

var _first_frame: int = 0
var _gap_from_ms: int = -1       # -1 until the new words have been seen
var _button: Button = null
var _plain: String = ""


func _init() -> void:
	one_shot = true
	timeout.connect(forget)


func _ready() -> void:
	set_process(what != null)


func _process(_delta: float) -> void:
	if _gap_from_ms < 0 and frames_drawn.call() - _first_frame >= SEEN_FRAMES:
		_gap_from_ms = clock_ms.call()
		set_process(false)


## True when this press on `it` is the second. After a first one the caller changes the words.
func press(it: Variant) -> bool:
	if what != null and what == it:
		if _gap_from_ms < 0:
			too_soon.emit()
			return false
		if clock_ms.call() - _gap_from_ms < MIN_GAP_MS:
			_gap_from_ms = clock_ms.call()
			too_soon.emit()
			return false
		forget()
		return true
	forget()
	what = it
	_first_frame = frames_drawn.call()
	_gap_from_ms = -1
	set_process(true)
	start(LAPSE_SEC)
	return false


## The same for a button, which says `again` until its second press or until the first is forgotten.
func press_button(b: Button, again: String) -> bool:
	if press(b):
		return true
	if _button == null:
		_button = b
		_plain = b.text
		b.text = again
	return false


func forget() -> void:
	if is_inside_tree():
		stop()
	set_process(false)
	if what == null:
		return
	what = null
	if is_instance_valid(_button):
		_button.text = _plain
	_button = null
	forgotten.emit()
