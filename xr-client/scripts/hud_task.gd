extends PanelContainer

## The card of a task for an agent (ADR-2262, decision 11): to whom, the whole text, and what may
## be done with it. voice_tasks.gd decides what it says; this only shows it and takes the press.

const XRTheme := preload("res://scripts/xr_theme.gd")
const HINT_META: StringName = &"hint"
const BTN := Vector2(200, 64)
## No press counts so soon after the card or a button on it has come up.
const SETTLE_MS: int = 500

signal chosen(what: String)

var _hud: Node = null
var _title := Label.new()
var _text := Label.new()
var _where := Label.new()
var _notice := Label.new()
var _row := HBoxContainer.new()
var _shown_ms: int = 0
var _clock_ms: Callable = Time.get_ticks_msec   # a test hands in its own


func setup(hud: Node) -> void:
	_hud = hud
	name = "TaskCard"
	visible = false
	z_index = 9  # under a decision card
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT, Control.PRESET_MODE_MINSIZE, 16)
	var frame: StyleBox = XRTheme.box(XRTheme.INK, XRTheme.LINE, 14)
	frame.set_content_margin_all(24)
	add_theme_stylebox_override("panel", frame)
	var box := VBoxContainer.new()
	box.add_theme_constant_override("separation", 14)
	add_child(box)
	_title.add_theme_font_size_override("font_size", 28)
	_where.add_theme_color_override("font_color", XRTheme.MUTED)
	_notice.add_theme_color_override("font_color", XRTheme.AMBER)
	for line: Label in [_title, _text, _where, _notice]:
		line.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		box.add_child(line)
	_text.name = "TaskText"
	_text.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_row.alignment = BoxContainer.ALIGNMENT_CENTER
	_row.add_theme_constant_override("separation", 24)
	box.add_child(_row)


## `buttons` are [what, label, hint]. The same ones again keep their place and their time.
func show_task(title: String, text: String, where: String, notice: String, buttons: Array) -> void:
	var now: Array = _row.get_children().map(func(b: Node) -> Array: return b.get_meta(&"spec"))
	if not visible or _text.text != text or now != buttons:
		_shown_ms = _clock_ms.call()
		for b: Node in _row.get_children():
			_row.remove_child(b)
			b.queue_free()
		for spec: Array in buttons:
			_row.add_child(_button(spec))
	_title.text = title
	_text.text = text
	_where.text = where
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


func put_away() -> void:
	if visible:
		visible = false
		_hud._refresh_overlay_shield()


func text() -> String:
	return "\n".join([_title.text, _text.text, _where.text, _notice.text]) if visible else ""
