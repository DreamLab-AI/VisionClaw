extends RefCounted

## Counts, over one press, the sound a microphone gives against the time that passes (ADR-2262).
## A microphone can state 48,000 frames a second and give little more than half of them, when a
## headset's tracking crowds the same USB line. The words then come out wrong and nothing says why.

## Below this share of what it states, sound is lost. A whole press may read a piece too few
## (some 20 ms), which is 2 % of the shortest time judged; clocks differ by far less.
const ENOUGH := 0.85
const LEAST_SEC := 1.0
## The device's buffer goes round: a read that comes later than this share of its length may have
## missed whole rounds, which is the fault of a slow picture and not of the microphone.
const BUFFER_SHARE := 0.9

var frames: int = 0
var seconds: float = 0.0
var _last_usec: int = -1       # -1 until the first sound


func reset() -> void:
	frames = 0
	seconds = 0.0
	_last_usec = -1


## One read, of `got` frames at `now_usec`, from a buffer of `room` frames at `rate`.
func add(got: int, now_usec: int, rate: float, room: int) -> void:
	if _last_usec < 0:
		# When the first sound was made is not known, so it only starts the clock.
		if got > 0:
			_last_usec = now_usec
		return
	var gap: float = (now_usec - _last_usec) / 1.0e6
	_last_usec = now_usec
	if gap * rate < room * BUFFER_SHARE:
		frames += got
		seconds += gap


## Frames that came in a second.
func pace() -> float:
	return frames / seconds if seconds > 0.0 else 0.0


func is_losing(rate: float) -> bool:
	return seconds >= LEAST_SEC and pace() < rate * ENOUGH
