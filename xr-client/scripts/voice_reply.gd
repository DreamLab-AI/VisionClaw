extends Node

## Speaks what hold to talk did (ADR-2262) into the wearer's ears: plain stereo, from nowhere
## in the room, so that it is not taken for a person's voice. The sound comes from the server in
## pieces and is played as it comes. Tests put a stand-in with the same functions in its place.

const RATE := 24000.0
const BUFFER_SEC := 0.5
## Enough to begin with that a slow line does not break the first word.
const BEGIN_FRAMES := 4800
## What has been given to the player and is still to be heard when the last piece is in.
const TAIL_SEC := BUFFER_SEC + 0.1

var _player: AudioStreamPlayer = null
var _waiting: Array[PackedVector2Array] = []
var _held: int = 0
var _all_in: bool = false
var _tail: float = 0.0
var _speaking: bool = false


## A reply has been asked for.
func begin() -> void:
	stop()
	_speaking = true


func add(frames: PackedVector2Array) -> void:
	if _speaking:
		_waiting.append(frames)
		_held += frames.size()


## Nothing more comes; what is there is still played.
func finish() -> void:
	_all_in = true
	_tail = TAIL_SEC


func stop() -> void:
	_speaking = false
	_all_in = false
	_waiting.clear()
	_held = 0
	if _player != null:
		_player.stop()


## From when it is asked for until its last word.
func is_speaking() -> bool:
	return _speaking


func step(delta: float) -> void:
	if not _speaking:
		return
	if _player == null or not _player.playing:
		if _held < BEGIN_FRAMES and not _all_in:
			return
		if _held > 0:
			_start()
	while not _waiting.is_empty():
		var out: AudioStreamGeneratorPlayback = _player.get_stream_playback()
		var piece: PackedVector2Array = _waiting[0]
		var room: int = mini(out.get_frames_available(), piece.size())
		if room == 0 or not out.push_buffer(piece.slice(0, room)):
			break
		_held -= room
		if room < piece.size():
			_waiting[0] = piece.slice(room)
			break
		_waiting.pop_front()
	if _all_in and _waiting.is_empty():
		_tail -= delta
		if _tail <= 0.0:
			stop()


func _start() -> void:
	if _player == null:
		_player = AudioStreamPlayer.new()
		var sound := AudioStreamGenerator.new()
		sound.mix_rate_mode = AudioStreamGenerator.MIX_RATE_CUSTOM
		sound.mix_rate = RATE
		sound.buffer_length = BUFFER_SEC
		_player.stream = sound
		add_child(_player)
	_player.play()
