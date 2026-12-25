extends RefCounted

## The microphone for hold to talk (ADR-2262). It runs only between `start` and `stop`.
## The samples come straight from the input device, not through an audio bus, so they can
## never reach the speakers. Tests put a stand-in with the same functions in its place.

const PERMISSION := "android.permission.RECORD_AUDIO"

signal answered(granted: bool)

var _wanted: bool = false   # between `start` and `stop`


func granted() -> bool:
	return OS.get_name() != "Android" or OS.get_granted_permissions().has(PERMISSION)


## Puts Android's question to the wearer; `answered` says what they chose.
func ask() -> void:
	var loop: MainLoop = Engine.get_main_loop()
	if not loop.on_request_permissions_result.is_connected(_on_answer):
		loop.on_request_permissions_result.connect(_on_answer)
	if OS.request_permission(PERMISSION):
		answered.emit.call_deferred(true)


func _on_answer(permission: String, yes: bool) -> void:
	if permission == PERMISSION:
		answered.emit(yes)


func start() -> bool:
	_wanted = true
	if AudioServer.set_input_device_active(true) != OK:
		return false
	# Whatever was left in the device's buffer was not said into this press.
	var _before := read()
	return true


func stop() -> void:
	_wanted = false
	AudioServer.set_input_device_active(false)


func rate() -> float:
	return AudioServer.get_input_mix_rate()


## How many frames the device's buffer holds. One that is read later than that has lost some.
func room() -> int:
	return AudioServer.get_input_buffer_length_frames()


## The time by a real clock: the time of a physics step is even, whatever the picture does.
func now_usec() -> int:
	return Time.get_ticks_usec()


## Whether it may hang on a cable the wearer can look at. A headset of its own has it built in.
func on_a_cable() -> bool:
	return OS.get_name() != "Android"


func read() -> PackedVector2Array:
	# The device has one switch, and the beat's player turns it off a moment after it is
	# stopped, which would be in the middle of this press. Nothing happens if it is on.
	if _wanted:
		AudioServer.set_input_device_active(true)
	var n: int = AudioServer.get_input_frames_available()
	return AudioServer.get_input_frames(n) if n > 0 else PackedVector2Array()
