extends PanelContainer

## The card of a task for an agent (ADR-2262, decision 11): to whom, the whole text, and what may
## be done with it. voice_tasks.gd decides what it says; this only shows it and takes the press.
## What the wearer confirms is what stands here (shown()), so it says when not all of it can.

const XRTheme := preload("res://scripts/xr_theme.gd")
const HINT_META: StringName = &"hint"
const BTN := Vector2(200, 64)
const MARGIN := 24.0
const GAP := 14.0
## No press counts so soon after the card or a button on it has come up.
const SETTLE_MS: int = 500

signal chosen(what: String)

var _hud: Node = null
var _title := Label.new()
var _key := Label.new()
var _text := Label.new()
var _where := Label.new()
var _notice := Label.new()
var _row := HBoxContainer.new()
var _shown_ms: int = 0
var _task: Dictionary = {}
var _clock_ms: Callable = Time.get_ticks_msec   # a test hands in its own


func setup(hud: Node) -> void:
	_hud = hud
	name = "TaskCard"
	visible = false
	z_index = 9  # under a decision card
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT, Control.PRESET_MODE_MINSIZE, 16)
	var frame: StyleBox = XRTheme.box(XRTheme.INK, XRTheme.LINE, 14)
	frame.set_content_margin_all(MARGIN)
	add_theme_stylebox_override("panel", frame)
	var box := VBoxContainer.new()
	box.add_theme_constant_override("separation", int(GAP))
	add_child(box)
	_title.add_theme_font_size_override("font_size", 28)
	_key.add_theme_color_override("font_color", XRTheme.MUTED)
	_where.add_theme_color_override("font_color", XRTheme.MUTED)
	_notice.add_theme_color_override("font_color", XRTheme.AMBER)
	for line: Label in [_title, _key, _text, _where, _notice]:
		line.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		box.add_child(line)
	_text.name = "TaskText"
	_text.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_row.alignment = BoxContainer.ALIGNMENT_CENTER
	_row.add_theme_constant_override("separation", 24)
	box.add_child(_row)


## `task` has agent, key, text, board and column. `buttons` are [what, label, hint]. The same ones
## again keep their place and their time.
func show_task(task: Dictionary, notice: String, buttons: Array) -> void:
	var text: String = _seen(task["text"])
	var now: Array = _row.get_children().map(func(b: Node) -> Array: return b.get_meta(&"spec"))
	if not visible or _text.text != text or now != buttons:
		_shown_ms = _clock_ms.call()
		for b: Node in _row.get_children():
			_row.remove_child(b)
			b.queue_free()
		for spec: Array in buttons:
			_row.add_child(_button(spec))
	_task = task.duplicate()
	_title.text = _title_of(task)
	_key.text = _key_of(task)
	_key.visible = _key.text != ""
	_text.text = text
	_where.text = _where_of(task)
	_notice.text = notice
	if not visible:
		visible = true
		_hud._refresh_overlay_shield()


func _button(spec: Array) -> Button:
	# Fires as the trigger is pulled over it: a press begun elsewhere is none.
	var b := XRTheme.press_fire(Button.new()) as Button
	b.name = "Task_" + str(spec[0])
	b.text = spec[1]
	b.custom_minimum_size = BTN
	b.set_meta(HINT_META, spec[2])
	b.set_meta(&"spec", spec)
	b.pressed.connect(_press.bind(str(spec[0])))
	return b


func _press(what: String) -> void:
	if int(_clock_ms.call()) - _shown_ms >= SETTLE_MS:
		chosen.emit(what)


func _title_of(task: Dictionary) -> String:
	return "Ask %s to" % _seen(task["agent"])


# The short form that the desktop shows too. Under the name and not in its line, so that no name
# can bring a key of its own.
func _key_of(task: Dictionary) -> String:
	var short: String = ServerTrust.short_npub(str(task["key"]))
	return "Its key: %s" % short if short != "" else ""


# A line for each, so that a name cannot pass for the other.
func _where_of(task: Dictionary) -> String:
	return "On the forum's board: %s\nIn the column: %s" % [_seen(task["board"]), _seen(task["column"])] if task["board"] != "" else ""


## The task as it stands on the card, or {} unless every character of it can be seen there.
func shown() -> Dictionary:
	if not visible or _task.is_empty() or not can_be_seen(_task, _notice.text):
		return {}
	if _title.text != _title_of(_task) or _key.text != _key_of(_task) or _text.text != _seen(_task["text"]) or _where.text != _where_of(_task):
		return {}
	return _task.duplicate()


## Whether the card can show all of `task` with this notice under it: there is room, and no
## character is invisible, turns the direction of writing or has no sign in the font.
func can_be_seen(task: Dictionary, notice: String) -> bool:
	for key: String in ["agent", "text", "board", "column"]:
		if str(task[key]).strip_edges() == "" or not _legible(str(task[key])):
			return false
	if _key_of(task) == "":
		return false
	var room: Vector2 = (get_parent_area_size() - Vector2(32.0, 32.0)) - Vector2.ONE * 2.0 * MARGIN
	var tall: float = BTN.y + 5.0 * GAP
	for part: Array in [[_title, _title_of(task)], [_key, _key_of(task)], [_text, _seen(task["text"])], [_where, _where_of(task)], [_notice, notice]]:
		tall += _height(part[0], part[1], room.x)
	return tall <= room.y


func _height(label: Label, text: String, width: float) -> float:
	return label.get_theme_font("font").get_multiline_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, width,
			label.get_theme_font_size("font_size"), -1,
			TextServer.BREAK_MANDATORY | TextServer.BREAK_WORD_BOUND | TextServer.BREAK_ADAPTIVE).y


func _legible(text: String) -> bool:
	return _seen(text) == text


# `text` with a question mark for every character that could not be seen for what it is.
func _seen(text: String) -> String:
	var out: String = ""
	var font: Font = _text.get_theme_font("font")
	for i: int in text.length():
		out += text[i] if _is_plain(text.unicode_at(i), font) else "?"
	return out


# A list of what may be there and not of what may not: letters that are written from left to
# right and stand by themselves, digits and signs.
func _is_plain(c: int, font: Font) -> bool:
	var known: bool = c >= 0x20 and c <= 0x7E or c >= 0xA1 and c <= 0x24F and c != 0xAD \
			or c >= 0x370 and c <= 0x52F and not (c >= 0x483 and c <= 0x489) or c >= 0x1E00 and c <= 0x1EFF \
			or c >= 0x2010 and c <= 0x2015 or c >= 0x2018 and c <= 0x201F or c in [0x2026, 0x20AC] \
			or c >= 0x3041 and c <= 0x3096 or c >= 0x30A1 and c <= 0x30FA or c >= 0x4E00 and c <= 0x9FFF or c >= 0xAC00 and c <= 0xD7A3
	return known and font.has_char(c)


func put_away() -> void:
	if visible:
		visible = false
		_hud._refresh_overlay_shield()


func text() -> String:
	return "\n".join([_title.text, _key.text, _text.text, _where.text, _notice.text]) if visible else ""
