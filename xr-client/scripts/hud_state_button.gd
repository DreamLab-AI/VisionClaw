extends Button

## The panel's one look for a control that has a state: its name on the left, and on the right a
## sign and a word (☑ On, ☐ Off, the value of a choice, or a dash and why it is not available).
## Never colour alone. A bright, double edge marks "on".

const XRTheme := preload("res://scripts/xr_theme.gd")
const STATE_FONT := 24
const GAP := 14.0

var on: bool = false
## "" while the control can be used.
var why_not: String = ""

var _state: Label = null
var _words: String = ""
var _tint: Color = XRTheme.MUTED


func _init() -> void:
	alignment = HORIZONTAL_ALIGNMENT_LEFT
	_state = Label.new()
	_state.name = "State"
	_state.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_state.set_anchors_preset(Control.PRESET_FULL_RECT)
	_state.offset_right = -GAP
	_state.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_state.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_state.add_theme_font_size_override("font_size", STATE_FONT)
	add_child(_state)


func _ready() -> void:
	_fit()


## A switch. `word` replaces "On" or "Off" where another says more.
func show_on(is_on: bool, word: String = "") -> void:
	on = is_on
	_words = "%s %s" % ["☑" if is_on else "☐", word if word != "" else ("On" if is_on else "Off")]
	_tint = XRTheme.CYAN if is_on else XRTheme.MUTED
	_refresh()


## A choice or a reading: `value`, in the colour of what is on when `bright`.
func show_value(value: String, bright: bool = false, tint: Color = XRTheme.CYAN) -> void:
	on = bright
	_words = value
	_tint = tint if bright else XRTheme.TEXT
	_refresh()


## `short` stands on the button ("" makes it available again).
func set_unavailable(short: String) -> void:
	why_not = short
	disabled = short != ""
	_refresh()


func state_text() -> String:
	return _state.text


func _refresh() -> void:
	var text_now: String = "— " + why_not if why_not != "" else _words
	_state.text = text_now
	_fit()
	_state.add_theme_color_override("font_color", XRTheme.MUTED if why_not != "" else _tint)
	XRTheme.apply_on(self, on and why_not == "")


# A Button measures its own text only.
func _fit() -> void:
	if not is_inside_tree():
		return
	var font: Font = get_theme_font("font")
	var widest: float = 0.0
	for line: String in text.split("\n"):
		widest = maxf(widest, font.get_string_size(line, HORIZONTAL_ALIGNMENT_LEFT, -1, get_theme_font_size("font_size")).x)
	custom_minimum_size.x = 0.0 if clip_text else \
			widest + font.get_string_size(_state.text, HORIZONTAL_ALIGNMENT_LEFT, -1, STATE_FONT).x + 4.0 * GAP
