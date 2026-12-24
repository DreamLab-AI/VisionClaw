extends Node

## Beat clock and memory activity in the headset (WP3 / WP5 / WP8).
##
## GraphScene creates one of these and hands it `/wss` text frames; it owns
## everything else so the scene keeps only thin hooks:
##   * BeatPulse (Rust, pulse.rs/beat.rs): the desktop's relayed `beatClock`,
##     server-clock offset from JSON ping/pong (RTT/2, minimum-RTT sample), the
##     controller tap tempo and the opt-in microphone analyser;
##   * one `beat_pulse` uniform per frame on the node-halo and edge-flow
##     materials the meshes are ACTUALLY using (a uniform swell — no
##     post-process, Invariant 2), held at 0 under reduced motion (ADR-2107: nothing
##     pulses; the HUD Beat readout still shows the tempo). Those are
##     scene-local duplicates made by spatial_environment.gd, replaced again on
##     every comfort toggle, so they are re-read from the meshes rather than
##     cached or taken from the shared .tres resources;
##   * memory_flash bursts (memory_bursts.gd) under the unit-scale effects root.
##
## Tap tempo: B/Y (Touch, Index, Cosmos, Focus 3) or a centred click of the LEFT
## trackpad/thumbstick (`primary_click`; Vive wands have no B/Y). Neither is bound
## elsewhere: trigger = grab/HUD, grip = panel/graph, menu or A/X = radial menu,
## stick or pad deflection = locomotion (a click is only a tap while the pad
## reads inside the locomotion dead zone, so it never moves the rig).
##
## Microphone (WP8): off by default, switched on under Settings › Voice & beat. While on, the
## HUD header shows a red "● Mic on" badge. Audio stays in memory for analysis and
## is discarded; it is never recorded, stored or sent anywhere. Mute turns it off and
## keeps it off; unmuting does not turn it on again, a press of Mic does. Only a lock at
## high confidence, confirmed twice, may drive the pulse.

const MemoryBursts := preload("res://scripts/memory_bursts.gd")

const PING_INTERVAL_SEC := 2.0
const HUD_REFRESH_SEC := 0.25
const TAP_DEADZONE := 0.15           # = graph_scene LOCOMOTION_DEADZONE
const MIC_BUS := "BeatMic"
## Layers whose own material carries `beat_pulse`: the node-halo quads, the near
## edge cylinders and the far edge ribbons (edge LOD).
const PULSE_MESHES: Array[String] = ["GraphRoot/NodesHaloMulti", "GraphRoot/EdgesMulti", "GraphRoot/EdgesRibbonMulti"]
## Meshes whose material may still carry the sphere-shell halo as next_pass.
const HALO_PASS_MESHES: Array[String] = ["GraphRoot/NodesMulti", "GraphRoot/NodesFadedMulti"]
const PULSE_EPSILON := 0.004

var reduced_motion: bool = true
var bursts_enabled: bool = true

var _bp: RefCounted = null           # Rust BeatPulse
var _client: RefCounted = null       # Rust BinaryProtocolClient (send_text)
var _hud: Node = null
var _left: XRController3D = null
var _right: XRController3D = null
var _bursts: Node3D = null
var _centre_fn: Callable = Callable()
var _scene: Node = null
var _pulse_targets: Array = []        # ShaderMaterials last written
var _last_pulse: float = -1.0
var _ping_t: float = 0.0
var _hud_t: float = 0.0
var _tap_was_down: bool = false
var _mic_player: AudioStreamPlayer = null
var _mic_capture: AudioEffectCapture = null
var _mic_on: bool = false
var _yielded: bool = false  # hold to talk has the microphone
var _muted: bool = false
var _tap_total: int = 0
var _rows_pushed: bool = false


## Wire to the scene. `effects_root` must be a unit-scale node (never GraphRoot);
## `centre_fn` returns the world position bursts fall back to (graph centre).
func setup(scene: Node, client: RefCounted, hud: Node, left: XRController3D, right: XRController3D,
		effects_root: Node3D, centre_fn: Callable) -> void:
	_scene = scene
	_client = client
	_hud = hud
	_left = left
	_right = right
	_centre_fn = centre_fn
	# gdext classes are no_init: construct through their static create().
	_bp = BeatPulse.create()
	_bursts = MemoryBursts.new()
	_bursts.name = "MemoryBursts"
	if effects_root != null:
		effects_root.add_child(_bursts)
	else:
		add_child(_bursts)


func bursts() -> Node3D:
	return _bursts


func beat() -> RefCounted:
	return _bp


## Offer a `/wss` text frame (`type` already parsed). True when consumed here.
func on_text(json: String, type: String) -> bool:
	match type:
		"beatClock", "pong":
			if _bp != null:
				_bp.handle_text(json)
			return true
		"memory_flash":
			on_memory_flash(json)
			return true
	return false


func on_memory_flash(json: String) -> void:
	var descs: Array = MemoryFlashCodec.parse(json)
	if descs.is_empty():
		return
	# ADR-2135: every flash pulls its agent (or, unnamed, every agent) towards
	# the memory vertex of the separated layout, whether or not bursts are drawn.
	if _client != null and _client.has_method("record_memory_flash"):
		for d: Dictionary in descs:
			_client.record_memory_flash(int(d.get("agent_id", -1)))
	if not bursts_enabled or _bursts == null:
		return
	# With the memory cloud shown and loaded (xr-cloud, memory_cloud_layer.gd),
	# a flash lands on its point(s) by the desktop's key → namespace rule and an
	# unmatched flash draws nothing, exactly as on the desktop. The triangle
	# budget is full with the cloud on, so those points are restyled through the
	# layer's set_row_emphasis (no new geometry); without that setter the flash
	# is unmatched. With no cloud on screen, a ring on a stable stand-in point
	# around the graph keeps memory activity visible in the headset.
	var cloud: Object = _cloud()
	var cloud_live: bool = cloud != null and cloud.has_method("resolve_flash") \
		and bool(cloud.call("is_enabled")) and bool(cloud.call("has_snapshot"))
	var centre: Vector3 = _centre_fn.call() if _centre_fn.is_valid() else Vector3(0, 1.2, -1.2)
	for d: Dictionary in descs:
		if cloud_live:
			if cloud.has_method("set_row_emphasis"):
				_bursts.spawn_rows(cloud.call("resolve_flash", String(d["key"]), String(d["namespace"])), d)
		else:
			_bursts.spawn(MemoryBursts.ambient_position(String(d["key"]), String(d["namespace"]), centre), d)


func _cloud() -> Object:
	return _scene.get("_memory_cloud") if _scene != null else null


# Push live row emphasis to the cloud each frame, and one empty call when the
# last flash ends so the sprites return to normal.
func _push_row_emphasis() -> void:
	if _bursts == null:
		return
	var live: bool = _bursts.rows_live()
	if not live and not _rows_pushed:
		return
	var cloud: Object = _cloud()
	if cloud == null or not cloud.has_method("set_row_emphasis"):
		_rows_pushed = false
		return
	var e: Dictionary = _bursts.row_emphasis()
	cloud.call("set_row_emphasis", e["rows"], e["tints"], e["gains"], e["scales"])
	_rows_pushed = live


## HUD intents: "beat_tap", "beat_mic:1|0", "memory_bursts:1|0".
func on_hud_action(action: String) -> void:
	if action == "beat_tap":
		tap()
	elif action.begins_with("beat_mic:"):
		set_mic_enabled(action.ends_with(":1"))
	elif action.begins_with("memory_bursts:"):
		bursts_enabled = action.ends_with(":1")
		if not bursts_enabled and _bursts != null:
			_bursts.clear_all()


func tap() -> void:
	_tap_total += 1
	if _bp != null:
		_bp.tap()
	_refresh_hud()


func tap_total() -> int:
	return _tap_total


func mic_on() -> bool:
	return _mic_on


## Opt-in microphone. On Android the RECORD_AUDIO runtime permission is asked
## for here, on the operator's explicit press, never at start-up; a denial
## leaves the mic off and says so on the HUD.
func set_mic_enabled(on: bool) -> void:
	if on == _mic_on:
		_refresh_hud()
		return
	if on and _muted:
		_notice("Microphone muted — turn Mute off first, then Mic on")
		_refresh_hud()
		return
	if on and OS.get_name() == "Android":
		var granted: PackedStringArray = OS.get_granted_permissions()
		if not granted.has("android.permission.RECORD_AUDIO"):
			OS.request_permissions()
			_notice("Microphone permission needed for beat sync — allow it, then turn Mic on again")
			_mic_on = false
			_refresh_hud()
			return
	_mic_on = on
	if on and not _yielded:
		_start_mic()
	else:
		_stop_mic()
	if _bp != null:
		_bp.set_mic_enabled(on)
	_refresh_hud()


func set_muted(on: bool) -> void:
	_muted = on
	if on:
		set_mic_enabled(false)


func _start_mic() -> void:
	var bus: int = AudioServer.get_bus_index(MIC_BUS)
	if bus < 0:
		AudioServer.add_bus()
		bus = AudioServer.bus_count - 1
		AudioServer.set_bus_name(bus, MIC_BUS)
		AudioServer.add_bus_effect(bus, AudioEffectCapture.new())
	# Muted: the capture effect still sees the signal, the speakers never do.
	AudioServer.set_bus_mute(bus, true)
	_mic_capture = AudioServer.get_bus_effect(bus, 0) as AudioEffectCapture
	if _mic_capture != null:
		_mic_capture.clear_buffer()
	if _mic_player == null:
		_mic_player = AudioStreamPlayer.new()
		_mic_player.name = "BeatMicInput"
		_mic_player.stream = AudioStreamMicrophone.new()
		_mic_player.bus = MIC_BUS
		add_child(_mic_player)
	_mic_player.play()


func _stop_mic() -> void:
	if _mic_player != null:
		_mic_player.stop()
	# The player lets go of the device only a moment later. Not while hold to talk has it.
	if not _yielded:
		AudioServer.set_input_device_active(false)
	if _mic_capture != null:
		_mic_capture.clear_buffer()


## Hold to talk needs the microphone for a moment (ADR-2262). There is one device, and
## stopping it for one stops it for both, so the beat lets go and takes it up again.
func yield_mic(on: bool) -> void:
	_yielded = on
	if not _mic_on:
		return
	if on:
		_stop_mic()
	else:
		_start_mic()


func _process(delta: float) -> void:
	_poll_tap_input()
	if _bp != null:
		_ping_t += delta
		if _ping_t >= PING_INTERVAL_SEC:
			_ping_t = 0.0
			if _client != null and _client.has_method("send_text"):
				_client.send_text(_bp.make_ping())
		if _mic_on and not _yielded and _mic_capture != null:
			# Hold to talk switches the device off when it lets go.
			AudioServer.set_input_device_active(true)
			var n: int = _mic_capture.get_frames_available()
			if n > 0:
				_bp.push_mic_frames(_mic_capture.get_buffer(n), AudioServer.get_mix_rate())
		_bp.process()
	var pulse: float = _bp.pulse(reduced_motion) if _bp != null else 0.0
	var targets: Array = pulse_materials()
	if absf(pulse - _last_pulse) > PULSE_EPSILON or targets != _pulse_targets:
		_last_pulse = pulse
		_pulse_targets = targets
		for m: ShaderMaterial in targets:
			m.set_shader_parameter("beat_pulse", pulse)
	if _bursts != null:
		_bursts.reduced_motion = reduced_motion
		_bursts.beat_pulse = pulse
		var cam: Node3D = get_viewport().get_camera_3d() if is_inside_tree() else null
		if cam != null:
			_bursts.set_head(cam.global_position)
		_push_row_emphasis()
	_hud_t += delta
	if _hud_t >= HUD_REFRESH_SEC:
		_hud_t = 0.0
		_refresh_hud()


## The halo and edge ShaderMaterials currently assigned to the graph meshes.
func pulse_materials() -> Array:
	var out: Array = []
	if _scene == null:
		return out
	for path: String in PULSE_MESHES:
		var mi: MultiMeshInstance3D = _scene.get_node_or_null(path)
		if mi != null and mi.material_override is ShaderMaterial:
			out.append(mi.material_override)
	for path: String in HALO_PASS_MESHES:
		var mi: MultiMeshInstance3D = _scene.get_node_or_null(path)
		if mi != null and mi.material_override != null and mi.material_override.next_pass is ShaderMaterial:
			out.append(mi.material_override.next_pass)
	return out


## Beat accessors read by xr-cloud's memory_cloud_layer.gd (`beat_source`):
## is_locked() — a clock is driving; beat_phase() — 0..1 within the beat, < 0
## when none; beat_pulse() — the raw 0..1 envelope (the reader applies its own
## reduced-motion policy).
func is_locked() -> bool:
	return _bp != null and bool(_bp.status().get("on", false))


func beat_phase() -> float:
	if not is_locked():
		return -1.0
	return float(_bp.status().get("phase", -1.0))


func beat_pulse() -> float:
	return float(_bp.pulse(false)) if _bp != null else 0.0


## Current pulse (0..1, reduced-motion scaled) for other layers.
func current_pulse() -> float:
	return maxf(_last_pulse, 0.0)


func _poll_tap_input() -> void:
	var down := false
	var hit: XRController3D = null
	for c: XRController3D in [_left, _right]:
		if c == null or not c.get_is_active():
			continue
		if c.is_button_pressed("by_button"):
			down = true
			hit = c
			break
		if c == _left and c.is_button_pressed("primary_click") \
				and c.get_vector2("primary").length() < TAP_DEADZONE:
			down = true
			hit = c
			break
	if down and not _tap_was_down:
		tap()
		# Settings › Comfort, Controller vibration: the scene's _pulse honours it.
		if hit != null and (_scene == null or bool(_scene.get("_haptics_on") if "_haptics_on" in _scene else true)):
			hit.trigger_haptic_pulse("haptic", 0.0, 0.3, 0.04, 0.0)
	_tap_was_down = down


func _refresh_hud() -> void:
	if _hud == null:
		return
	var line: String = String(_bp.status_line()) if _bp != null else "Beat: unavailable"
	var mic_state: String = "off"
	if _bp != null and _mic_on:
		mic_state = String(_bp.status().get("mic_state", "listening"))
	if _hud.has_method("set_beat_status"):
		_hud.set_beat_status(line, _mic_on)


func _notice(text: String) -> void:
	if _hud != null and _hud.has_method("flash_notice"):
		_hud.flash_notice(text)


func _exit_tree() -> void:
	_stop_mic()
	if _bp != null:
		_bp.set_mic_enabled(false)
