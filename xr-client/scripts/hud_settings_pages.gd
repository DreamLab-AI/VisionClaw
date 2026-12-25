extends RefCounted

## Settings: comfort, voice and beat, the server, help, and what is installed.

const XRTheme := preload("res://scripts/xr_theme.gd")
const Widgets := preload("res://scripts/hud_widgets.gd")
const StateButton := preload("res://scripts/hud_state_button.gd")
const TAP_HINT := "Tap in time with the music. Or press B/Y, or click the centre of the left stick"
const WIDE := 900.0

var motion: StateButton = null
var room: StateButton = null
var haptics: StateButton = null
var low_cost: StateButton = null
var dwell_value: Label = null
var voice: StateButton = null
var voice_hold: Button = null
var voice_line: Label = null
var spoken: StateButton = null
var beat_mic: StateButton = null
var beat_tap: Button = null
var beat_line: Label = null
var bursts: StateButton = null
var server_line: Label = null
var help_text: RichTextLabel = null
var build_text: Label = null
var stats: Label = null
var details: Label = null

var _w: Widgets = null


func build(w: Widgets, reconnect: Callable) -> Dictionary:
	_w = w
	return {"comfort": _comfort(), "voice": _voice(), "server": _server(reconnect), "help": _help(), "about": _about()}


func _switch(text: String, action: String, hint: String) -> StateButton:
	var b: StateButton = _w.state(text, func() -> void: pass, hint)
	b.pressed.connect(func() -> void:
		b.show_on(not b.on)
		_w.emit.call("%s:%d" % [action, 1 if b.on else 0]))
	b.show_on(false)
	return b


func _comfort() -> Control:
	var p := _w.page()
	motion = _switch("Reduce motion", "visual_motion", "Keeps the scene calm, and cuts in the dark instead of gliding")
	motion.show_on(true)
	room = _switch("See the room", "passthrough", "Shows the real room behind the graph")
	haptics = _w.state("Controller vibration", "haptics_toggle", "A light tap on pointing, taking hold and pressing")
	low_cost = _switch("Low-cost visuals", "visual_quality", "Simpler pictures when the headset struggles")
	for b: Control in [motion, room, haptics, low_cost]:
		p.add_child(b)
	var dwell := _w.stepper("DwellRow", "dwell", "Look to select", "How long your gaze must rest on a node to select it without hands")
	dwell_value = dwell.get_node("Value")
	p.add_child(dwell)
	set_headset(600, true)
	set_passthrough(false, false)
	return p


func _voice() -> Control:
	var p := _w.page(8)
	var r := _w.row("VoiceRow")
	voice = _w.state("Voice", func() -> void: _w.emit.call("voice:%d" % (0 if voice.on else 1)),
			"Lets you speak commands while you hold the control. Off at every start; nothing said is kept")
	voice.name = "VoiceToggle"
	voice.size_flags_stretch_ratio = 0.7
	voice_hold = _w.button("Hold to talk", func() -> void: pass, "Hold while you speak, then let go. Or click and hold the right stick")
	voice_hold.name = "VoiceHold"
	r.add_child(voice)
	r.add_child(voice_hold)
	p.add_child(r)
	voice_line = _w.line("", "What hold to talk is doing", Widgets.SMALL)
	voice_line.name = "VoiceLine"
	p.add_child(voice_line)
	spoken = _w.state("Spoken replies", func() -> void: _w.emit.call("spoken_replies:%d" % (0 if spoken.on else 1)),
			"Says aloud what came of a command, to you alone. Silent while muted, and stops when you hold to talk")
	spoken.name = "SpokenReplies"
	p.add_child(spoken)
	p.add_child(_w.prose("Say  “go to …”, “go back”, “fit view”, “mute”, “show” or “hide” knowledge, ontology, agents, memory or labels, "
			+ "or a place: “agents”, “room”, “legend”. The whole list is under Help.", WIDE))
	p.add_child(_w.header("Beat"))
	var b := _w.row("BeatRow")
	beat_mic = _w.state("Hear the beat", func() -> void: _w.emit.call("beat_mic:%d" % (0 if beat_mic.on else 1)),
			"Moves the scene to the music the microphone hears. The sound never leaves the headset")
	beat_mic.name = "BeatMic"
	b.add_child(beat_mic)
	beat_tap = _w.button("Tap the beat", "beat_tap", TAP_HINT)
	beat_tap.name = "BeatTap"
	b.add_child(beat_tap)
	p.add_child(b)
	beat_line = _w.line("Beat: off", "Where the beat comes from, how fast it is and how sure", Widgets.SMALL)
	beat_line.name = "BeatStatus"
	p.add_child(beat_line)
	bursts = _switch("Flashes when memory is used", "memory_bursts", "A ring where an agent reads or writes a memory")
	bursts.name = "MemoryBursts"
	bursts.show_on(true)
	p.add_child(bursts)
	set_voice(false, false, "")
	set_spoken_replies(true, "")
	set_beat("Beat: off", false)
	return p


func _server(reconnect: Callable) -> Control:
	var p := _w.page()
	server_line = _w.prose("", WIDE, 28)
	server_line.name = "ServerLine"
	server_line.add_theme_color_override("font_color", XRTheme.TEXT)
	p.add_child(server_line)
	var server := _w.button("Choose a server…", "server_address", "Another server, or its address typed")
	server.name = "ServerButton"
	p.add_child(server)
	p.add_child(_w.button("Reconnect", reconnect, "Hangs up and dials again, the graph and the room"))
	return p


func _help() -> Control:
	var p := _w.page()
	var region := _w.scroll_region(524)
	help_text = RichTextLabel.new()
	help_text.bbcode_enabled = true
	help_text.fit_content = true
	help_text.scroll_active = false
	help_text.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	help_text.add_theme_font_size_override("normal_font_size", 24)
	help_text.add_theme_font_size_override("bold_font_size", 24)
	(region.get_meta("scroll") as ScrollContainer).add_child(help_text)
	p.add_child(region)
	set_bare_hands(false)
	return p


func _about() -> Control:
	var p := _w.page()
	p.add_child(_w.header("Installed"))
	build_text = _w.prose("", WIDE)
	build_text.name = "BuildStamp"
	p.add_child(build_text)
	p.add_child(_w.header("Running"))
	stats = _w.prose("", WIDE)
	stats.name = "DebugStats"
	p.add_child(stats)
	details = _w.prose("", WIDE)
	details.name = "Details"
	p.add_child(details)
	return p


# --- what the scene reports -------------------------------------------------------------

func set_headset(dwell_ms: int, haptics_on: bool) -> void:
	dwell_value.text = "%.1f s" % (float(dwell_ms) / 1000.0)
	haptics.show_on(haptics_on)


func set_passthrough(offered: bool, on: bool) -> void:
	room.show_on(on)
	room.set_unavailable("" if offered else "not on this headset")
	room.set_meta(Widgets.HINT_META, str(room.get_meta(Widgets.HINT_BASE_META)) if offered \
			else "This headset does not offer its cameras to VisionClaw")


func set_comfort(reduced_motion: bool, cheap: bool) -> void:
	motion.show_on(reduced_motion)
	low_cost.show_on(cheap)


func set_voice(on: bool, ready_to_hear: bool, line: String) -> void:
	voice.show_on(on)
	voice_hold.disabled = not ready_to_hear
	voice_line.text = line


func set_spoken_replies(on: bool, why_not: String) -> void:
	spoken.show_on(on)
	spoken.set_unavailable(why_not)


## Whether the button is held now. It is let go when the ray leaves the panel or the page goes.
func voice_held() -> bool:
	return voice_hold.is_visible_in_tree() and not voice_hold.disabled and voice_hold.is_pressed()


func set_beat(line: String, mic_on: bool) -> void:
	if beat_line.text != line:
		beat_line.text = line
	if beat_mic.on != mic_on or beat_mic.state_text() == "":
		beat_mic.show_on(mic_on)


func set_bare_hands(on: bool) -> void:
	var rows: Array[Array] = _hand_rows() if on else _controller_rows()
	rows.append(["", ""])
	rows.append(["[b][color=#79dfef]WHAT CAN BE SAID[/color][/b]", ""])
	for p: PackedStringArray in VoiceGrammar.phrases():
		rows.append([p[0], p[1]])
	help_text.text = _bbcode(rows)
	if beat_tap != null:
		beat_tap.set_meta(Widgets.HINT_META, "Tap in time with the music" if on else TAP_HINT)


func _hand_rows() -> Array[Array]:
	return [
		["[b][color=#79dfef]NODE[/color][/b]", ""],
		["Point at a node", "Show its name"],
		["Pinch on a node", "Select it; keep pinching to carry the node"],
		["…open your fingers", "Lets go; the node rejoins the physics"],
		["Pinch twice on a node", "Open its page card"],
		["Pinch on a link between boxes", "Go to the link's far end"],
		["Thumb to MIDDLE finger, node", "Its menu: page, go there, relations, pin…"],
		["Thumb to MIDDLE finger, space", "The best-connected nodes, to go to one"],
		["", ""],
		["[b][color=#79dfef]BOXES[/color][/b]", ""],
		["Pinch on a box frame", "Focus that box"],
		["Fist on a box frame", "Move the box"],
		["Fist on a corner handle", "Resize the box"],
		["", ""],
		["[b][color=#79dfef]GRAPH[/color][/b]", ""],
		["BOTH fists", "Seize the whole graph, or the room you are in"],
		["  hands apart / together", "Scale"],
		["  twist your hands", "Rotate"],
		["  move hands together", "Carry"],
		["  Fit view, below", "Back to its own size and place"],
		["", ""],
		["[b][color=#79dfef]PANEL & MOVE[/color][/b]", ""],
		["Hold an open palm to your face", "Bring this panel in front of you"],
		["Fist on the panel itself", "Pick up & move the panel"],
		["Touch a button, or point and pinch", "Click it"],
		["Pinch and hold at the floor, then let go", "Go there"],
		["Pinch at nothing and pull sideways", "Turn"],
		["Turning, teleport, menus and this panel", "Need your hand raised to about your chest"],
		["Pinch and hold “Hold to talk” (Settings › Voice & beat)", "Speak a command, then let go"],
	]


func _controller_rows() -> Array[Array]:
	return [
		["[b][color=#79dfef]NODE[/color][/b]", ""],
		["Point at a node", "Show its name"],
		["Trigger on a node", "Select it; keep it pulled to carry the node"],
		["…release the trigger", "Lets go; the node rejoins the physics"],
		["Trigger — double-pull on a node", "Open its page card"],
		["Trigger on a link between boxes", "Go to the link's far end"],
		["Menu button (or A/X) on a node", "Its menu: page, go there, relations, pin…"],
		["Menu button on empty space", "The best-connected nodes, to go to one"],
		["", ""],
		["[b][color=#79dfef]BOXES[/color][/b]", ""],
		["Trigger on a box frame", "Focus that box"],
		["One grip on a box frame", "Move the box"],
		["One grip on a corner handle", "Resize the box"],
		["", ""],
		["[b][color=#79dfef]GRAPH[/color][/b]", ""],
		["BOTH grips (two hands)", "Seize the whole graph, or the room you are in"],
		["  hands apart / together", "Scale"],
		["  twist your hands", "Rotate"],
		["  move hands together", "Carry"],
		["  Fit view, below", "Back to its own size and place"],
		["", ""],
		["[b][color=#79dfef]PANEL & MOVE[/color][/b]", ""],
		["Hold the Menu button (or A/X)", "Bring this panel in front of you"],
		["One grip while near this panel", "Pick up & move the panel"],
		["Trackpad, or LEFT thumbstick", "Fly through the graph"],
		["RIGHT thumbstick sideways", "Turn"],
		["RIGHT thumbstick forward, then let go", "Go to the ring on the floor"],
		["Point at the panel + trigger", "Click a button"],
		["", ""],
		["[b][color=#79dfef]BEAT[/color][/b]", ""],
		["B/Y, or click the LEFT pad/stick centre", "Tap the beat (Settings › Voice & beat shows it)"],
		["Click and HOLD the RIGHT pad/stick centre", "Speak a command, then let go (turn Voice on under Settings)"],
	]


func _bbcode(rows: Array[Array]) -> String:
	var lines: Array[String] = []
	for r: Array in rows:
		if String(r[1]).is_empty():
			lines.append(String(r[0]))
		else:
			lines.append("%s  [color=#8fd0ff]→[/color]  %s" % [r[0], r[1]])
	return "\n".join(lines)
