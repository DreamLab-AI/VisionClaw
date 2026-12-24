extends VBoxContainer

## The panel's keyboard: the line being typed, four rows of ten keys, and the row that ends it.
## Every key fires on press (Invariant 4). onscreen_keyboard.gd holds the text and the rules.

signal submitted(text: String)
signal cancelled()

const Model := preload("res://scripts/onscreen_keyboard.gd")
const XRTheme := preload("res://scripts/xr_theme.gd")
const HINT_META: StringName = &"hint"
const KEY_H := 60
const GAP := 8

var model := Model.new()
var keys: Dictionary = {}       # key id → Button
var entry: Label = null

var _prompt: String = ""


## `extra` is a key of the caller's own between Cancel and Space, or null.
func setup(prompt: String, done: String, done_hint: String, extra: Button = null) -> void:
	_prompt = prompt
	add_theme_constant_override("separation", GAP)
	entry = Label.new()
	entry.name = "Entry"
	entry.custom_minimum_size = Vector2(0, KEY_H)
	entry.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	entry.clip_text = true
	entry.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	entry.set_meta(HINT_META, "What you are typing")
	add_child(entry)
	var grid := GridContainer.new()
	grid.name = "Keys"
	grid.columns = 10
	grid.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	grid.add_theme_constant_override("h_separation", GAP)
	grid.add_theme_constant_override("v_separation", GAP)
	for c: String in Model.character_keys():
		grid.add_child(_key(c, c.to_upper(), "Type “%s”" % c, 1.0))
	add_child(grid)
	var bottom := HBoxContainer.new()
	bottom.name = "Controls"
	bottom.add_theme_constant_override("separation", GAP)
	bottom.add_child(_key(Model.CANCEL, "Cancel", "Close the keyboard and change nothing", 1.3))
	if extra != null:
		extra.custom_minimum_size = Vector2(0, KEY_H)
		extra.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		extra.size_flags_stretch_ratio = 2.4
		extra.clip_text = true
		extra.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		bottom.add_child(extra)
	bottom.add_child(_key(Model.SPACE, "Space", "Type a space", 2.0))
	bottom.add_child(_key(Model.BACKSPACE, "Delete", "Delete the last character", 1.3))
	bottom.add_child(_key(Model.ENTER, done, done_hint, 1.6))
	add_child(bottom)
	refresh()


## Opens with `text` in the line.
func open(text: String = "") -> void:
	model.text = text.substr(0, Model.MAX_CHARS)
	visible = true
	refresh()


func press(key: String) -> void:
	var r: Dictionary = model.press(key)
	refresh()
	match str(r["event"]):
		"submit":
			submitted.emit(str(r["text"]))
		"cancel":
			cancelled.emit()


func refresh() -> void:
	var t: String = model.text
	# "|" is the caret: only glyphs of the HUD font.
	entry.text = "%s|" % t if not t.is_empty() else "| %s" % _prompt
	entry.add_theme_color_override("font_color", XRTheme.TEXT if not t.is_empty() else XRTheme.MUTED)


func _key(key: String, label: String, hint: String, stretch: float) -> Button:
	var b := XRTheme.press_fire(Button.new()) as Button
	b.name = "Key_%d" % key.unicode_at(0) if key.length() == 1 else "Key_%s" % key
	b.text = label
	b.custom_minimum_size = Vector2(0, KEY_H)
	b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	b.size_flags_stretch_ratio = stretch
	b.focus_mode = Control.FOCUS_NONE
	b.set_meta(HINT_META, hint)
	b.pressed.connect(press.bind(key))
	keys[key] = b
	return b
