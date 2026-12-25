extends PanelContainer

## The headset's own screens for reaching a server (ADR-2246): its address, a certificate to
## confirm, one that has changed, a key that waits for approval, and what went wrong. Drawn
## over the HUD's pages, so a ray, a pinch or a finger presses it like any page. Shows and
## asks; connection_guide.gd decides.

signal address_chosen(base: String)
signal trusted(problem: Dictionary)
signal replaced(problem: Dictionary)
signal retry_pressed()
signal closed()

const XRTheme := preload("res://scripts/xr_theme.gd")
const NetTrust := preload("res://scripts/net_trust.gd")
const ROWS: Array[String] = ["1234567890", "qwertyuiop", "asdfghjkl-", "zxcvbnm._:"]
const SNIPPETS: Array[String] = ["https://", ".local", "/", "[", "]"]
const MAX_CHARS: int = 200
# The entry's width before it is first laid out.
const ENTRY_MIN_W: float = 1100.0
const KEY_H: float = 64.0
# As the HUD's approval buttons: the second press must be another press, and soon.
const CONFIRM_MIN_GAP_MS: int = 600
const CONFIRM_SECONDS: float = 6.0
# A screen can take another's place under a finger or a ray that is pressing already.
const SETTLE_MS: int = 800
const WARN := Color("ffcf70")
const ALARM := Color("ff9a9a")

## "", "address", "busy", "first_use", "changed", "replace", "approval" or "problem".
var screen: String = ""
var problem: Dictionary = {}
var typed: String = ""

var _title: Label
var _body: Label
var _content: VBoxContainer
var _buttons: HBoxContainer
var _entry: Label
var _armed: Button = null
var _armed_text: String = ""
var _armed_ms: int = 0
var _opened_ms: int = 0
var _clock_ms: Callable = Time.get_ticks_msec   # a test hands in its own
var _timer: Timer


func _init() -> void:
	name = "ConnectionPanel"
	visible = false
	z_index = 20
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	var margin := MarginContainer.new()
	for side: String in ["left", "top", "right", "bottom"]:
		margin.add_theme_constant_override("margin_" + side, 22)
	add_child(margin)
	var box := VBoxContainer.new()
	box.add_theme_constant_override("separation", 14)
	margin.add_child(box)
	_title = _label("", 40, XRTheme.CYAN)
	_title.name = "Title"
	box.add_child(_title)
	_body = _label("", 28, XRTheme.TEXT)
	_body.name = "Body"
	_body.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	box.add_child(_body)
	_content = VBoxContainer.new()
	_content.name = "Content"
	_content.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_content.add_theme_constant_override("separation", 6)
	box.add_child(_content)
	_buttons = HBoxContainer.new()
	_buttons.name = "Buttons"
	_buttons.add_theme_constant_override("separation", 12)
	box.add_child(_buttons)
	_timer = Timer.new()
	_timer.one_shot = true
	_timer.timeout.connect(disarm)
	add_child(_timer)


# --- the screens --------------------------------------------------------------------

## `recent` are server addresses, newest first; `note` is said under the title.
func show_address(current: String, recent: Array[String], note: String = "") -> void:
	_open("address", "Which server?", XRTheme.CYAN)
	typed = _shown(current)
	_say(note if note != "" else "Type the address your browser uses, for example https://server.local:3001",
			WARN if note != "" else XRTheme.MUTED)
	_entry = _label("", 32, XRTheme.TEXT)
	_entry.name = "Entry"
	_entry.custom_minimum_size.y = KEY_H
	_entry.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_entry.clip_text = true
	_entry.add_theme_stylebox_override("normal", XRTheme.box(Color("0f1c2e"), XRTheme.CYAN))
	_content.add_child(_entry)
	if not recent.is_empty():
		var row := HBoxContainer.new()
		row.name = "Recent"
		row.add_theme_constant_override("separation", 6)
		row.add_child(_label("Recent", 22, XRTheme.MUTED))
		for base: String in recent:
			var b := _key(_shown(base).trim_prefix("https://"), func() -> void: _set_typed(_shown(base)))
			b.clip_text = true
			b.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
			b.add_theme_font_size_override("font_size", 22)
			row.add_child(b)
		_content.add_child(row)
	for keys: String in ROWS:
		var row := HBoxContainer.new()
		row.add_theme_constant_override("separation", 6)
		for c: String in keys:
			row.add_child(_key(c, func() -> void: _set_typed(typed + c)))
		_content.add_child(row)
	var last := HBoxContainer.new()
	last.add_theme_constant_override("separation", 6)
	for s: String in SNIPPETS:
		last.add_child(_key(s, func() -> void: _set_typed(typed + s)))
	last.add_child(_key("Delete", func() -> void: _set_typed(typed.left(-1))))
	last.add_child(_key("Clear", func() -> void: _set_typed("")))
	_content.add_child(last)
	_button("Close", closed.emit)
	_button("Connect", _submit, true)
	_set_typed(typed)


func show_busy(authority: String) -> void:
	_open("busy", "Connecting", XRTheme.CYAN)
	_say("Trying %s" % authority)
	_button("Close", closed.emit)


func show_first_use(p: Dictionary) -> void:
	_open("first_use", "Is this your server?", WARN)
	problem = p
	var cert: Dictionary = p.get("certificate", {})
	_say(("%s signs its own certificate, so nobody else vouches for it. Compare this fingerprint with the "
			+ "SHA-256 fingerprint of the certificate on the server, or in a browser on the server itself. "
			+ "Trust it only if every pair is the same.") % p.get("authority", "")
			+ (" This headset's record of confirmed certificates was damaged, so it may have confirmed another for this server before."
			if p.get("damaged", false) else ""))
	_content.add_child(_fingerprint(str(cert.get("fingerprint", "")), 46, XRTheme.TEXT))
	_content.add_child(_facts(cert))
	_button("Do not trust", closed.emit)
	_confirm("Trust this server", "Press again to trust it", func() -> void: trusted.emit(problem))


func show_changed(p: Dictionary) -> void:
	_open("changed", "Not connected: the certificate has changed", ALARM)
	problem = p
	var cert: Dictionary = p.get("certificate", {})
	var lost: bool = str(p.get("kind", "")) == "public_lost"
	_say((("%s used to show a certificate that a public authority vouched for, and now shows one it signed itself. "
			if lost else "%s does not show the certificate that you confirmed. ")
			+ "Somebody may be posing as your server. Nothing was sent. Go on only if you know that its certificate was replaced.")
			% p.get("authority", ""))
	var pair := HBoxContainer.new()
	pair.add_theme_constant_override("separation", 40)
	if not lost:
		pair.add_child(_captioned("Confirmed", str(p.get("expected", "")), XRTheme.TEXT))
	pair.add_child(_captioned("Shown now", str(cert.get("fingerprint", "")), ALARM))
	_content.add_child(pair)
	_content.add_child(_facts(cert))
	_button("Close", closed.emit)
	_button("Try again", retry_pressed.emit)
	# Only a certificate that would be trusted if it were the first one can take the pin's place.
	if p.has("replacement"):
		_button("It was replaced", func() -> void: show_replacement(p))


## The new certificate, to be confirmed in place of the old one, which holds until then.
func show_replacement(p: Dictionary) -> void:
	_open("replace", "Trust the new certificate?", WARN)
	problem = p
	var cert: Dictionary = p.get("certificate", {})
	var public: bool = str(p.get("replacement", "")) == "public"
	_say((("A public authority vouches for the new certificate of %s."
			if public else "%s signs its new certificate itself. Compare its fingerprint with the one on the server, "
			+ "as you did the first time.") % p.get("authority", "")) + " The old one stays until you trust this one.")
	var pair := HBoxContainer.new()
	pair.add_theme_constant_override("separation", 40)
	if p.has("expected"):
		pair.add_child(_captioned("Confirmed before", str(p.get("expected", "")), XRTheme.MUTED))
	pair.add_child(_captioned("New", str(cert.get("fingerprint", "")), XRTheme.TEXT))
	_content.add_child(pair)
	_content.add_child(_facts(cert))
	_button("Keep the old one", closed.emit)
	_confirm("Trust the new one", "Press again to trust it", func() -> void: replaced.emit(problem))


## `npub` is the whole key, `short` as the desktop's People and roles shows it.
func show_approval(authority: String, short: String, npub: String) -> void:
	_open("approval", "Waiting for approval", WARN)
	_say(("%s does not know this headset yet, so it cannot let you into the room. "
			+ "Ask its owner to open People and roles and give this key a role:") % authority)
	var s := _label(short, 64, XRTheme.TEXT)
	s.name = "ShortKey"
	_content.add_child(s)
	_content.add_child(_label("The whole key", 26, XRTheme.MUTED))
	var groups: PackedStringArray = []
	for i: int in range(0, npub.length(), 7):
		groups.append(npub.substr(i, 7))
	var whole := _label("   ".join(groups.slice(0, 5)) + "\n" + "   ".join(groups.slice(5)), 38, XRTheme.TEXT)
	whole.name = "WholeKey"
	_content.add_child(whole)
	_content.add_child(_label("This key is not a secret. The headset asks again every minute.", 26, XRTheme.MUTED))
	_button("Close", closed.emit)
	_button("Another server", func() -> void: address_chosen.emit(""))
	_button("Try now", retry_pressed.emit, true)


func show_problem(title: String, text: String) -> void:
	_open("problem", title, WARN)
	_say(text)
	_button("Close", closed.emit)
	_button("Change address", func() -> void: address_chosen.emit(""))
	_button("Try again", retry_pressed.emit, true)


func dismiss() -> void:
	disarm()
	screen = ""
	problem = {}
	visible = false


# --- the address --------------------------------------------------------------------

# Addresses are shown as a browser has them.
static func _shown(base: String) -> String:
	if base != "" and not ServerTrust.read_address(base).has("base"):
		return ""  # one with a password or a token in it, from outside the panel
	return base.replace("wss://", "https://").replace("ws://", "http://")


func _set_typed(text: String) -> void:
	typed = text.left(MAX_CHARS)
	disarm()
	_entry.text = _tail("%s|" % typed)


# The end of a long address is where the typing is, so the beginning goes out of sight.
func _tail(text: String) -> String:
	var font: Font = _entry.get_theme_font("font")
	var size_px: int = _entry.get_theme_font_size("font_size")
	var room: float = maxf(_entry.size.x, ENTRY_MIN_W) - 40.0
	var shown: String = text
	while shown.length() > 2 and font.get_string_size(shown, HORIZONTAL_ALIGNMENT_LEFT, -1, size_px).x > room:
		shown = "…" + shown.substr(2 if shown.begins_with("…") else 1)
	return shown


func _submit() -> void:
	var a: Dictionary = ServerTrust.read_address(typed)
	if a.has("error"):
		_say(str(a["error"]), ALARM)
		return
	var button := _buttons.get_child(-1) as Button
	if not bool(a["secure"]) and not bool(a["loopback"]) and not _twice(button, "Connect anyway"):
		_say(NetTrust.EXPOSED + " Use https:// if the server offers it.", ALARM)
		return
	address_chosen.emit(str(a["base"]))


# --- pressing twice -------------------------------------------------------------------

# True on the second press of `button`; the first one relabels it `again`.
func _twice(button: Button, again: String) -> bool:
	if _armed == button:
		if _clock_ms.call() - _armed_ms < CONFIRM_MIN_GAP_MS:
			_armed_ms = _clock_ms.call()
			return false
		disarm()
		return true
	disarm()
	_armed = button
	_armed_text = button.text
	_armed_ms = _clock_ms.call()
	button.text = again
	_timer.start(CONFIRM_SECONDS)
	return false


## Forgets the first of two presses.
func disarm() -> void:
	if _timer.is_inside_tree():
		_timer.stop()
	if is_instance_valid(_armed):
		_armed.text = _armed_text
	_armed = null


# --- building ---------------------------------------------------------------------------

func _open(what: String, title: String, colour: Color) -> void:
	disarm()
	screen = what
	_opened_ms = _clock_ms.call()
	problem = {}
	for box: Container in [_content, _buttons]:
		for c: Node in box.get_children():
			box.remove_child(c)
			c.queue_free()
	_title.text = title
	_title.add_theme_color_override("font_color", colour)
	visible = true


func _say(text: String, colour: Color = XRTheme.TEXT) -> void:
	_body.text = text
	_body.add_theme_color_override("font_color", colour)


func _label(text: String, font_size: int, colour: Color) -> Label:
	var l := Label.new()
	l.text = text
	l.add_theme_font_size_override("font_size", font_size)
	l.add_theme_color_override("font_color", colour)
	return l


func _key(text: String, act: Callable) -> Button:
	var b := XRTheme.press_fire(Button.new()) as Button
	b.text = text
	b.custom_minimum_size.y = KEY_H
	b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	b.focus_mode = Control.FOCUS_NONE
	b.pressed.connect(act)
	return b


func _button(text: String, act: Callable, main: bool = false) -> Button:
	var b := _key(text, act)
	b.custom_minimum_size.y = KEY_H * 1.1
	if main:
		b.add_theme_stylebox_override("normal", XRTheme.box(Color("24495d"), XRTheme.CYAN, 10, 2))
	_buttons.add_child(b)
	return b


func _confirm(text: String, again: String, act: Callable) -> void:
	var b: Button = _button(text, func() -> void: pass)
	b.pressed.connect(func() -> void:
		if _clock_ms.call() - _opened_ms >= SETTLE_MS and _twice(b, again):
			act.call())


# Eight pairs to a row, in columns, so that they can be read off one by one.
func _fingerprint(text: String, font_size: int, colour: Color) -> GridContainer:
	var g := GridContainer.new()
	g.name = "Fingerprint"
	g.columns = 8
	g.add_theme_constant_override("h_separation", 22)
	g.add_theme_constant_override("v_separation", 6)
	for pair: String in text.split(":", false):
		g.add_child(_label(pair, font_size, colour))
	return g


func _captioned(caption: String, text: String, colour: Color) -> VBoxContainer:
	var box := VBoxContainer.new()
	box.add_child(_label(caption, 26, XRTheme.MUTED))
	box.add_child(_fingerprint(text, 36, colour))
	return box


func _facts(cert: Dictionary) -> Label:
	var names: Array = cert.get("names", [])
	var l := _label("Made for %s. Valid until %s." % [", ".join(names.slice(0, 6)), cert.get("not_after", "")],
			26, XRTheme.MUTED)
	l.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	return l
