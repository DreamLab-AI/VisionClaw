extends RefCounted

## What the panel's pages are built from. A control made here has the size, the look, the hint and
## the press rule of every other one, so a page only says what it offers.

const XRTheme := preload("res://scripts/xr_theme.gd")
const BackendCaps := preload("res://scripts/backend_caps.gd")
const StateButton := preload("res://scripts/hud_state_button.gd")
const HINT_META: StringName = &"hint"
const HINT_BASE_META: StringName = &"hint_base"
const CAP_META: StringName = &"cap"
## 4.0 degrees at one metre, 32 mm under a finger (docs/XR-client.md, "Sizes").
const BTN_H: int = 64
const GAP: int = 12
## The smallest text on the panel: 1.4 degrees.
const SMALL: int = 22
const SCROLL_STEP: int = 152

## Sends a control's action to the scene.
var emit: Callable
## Button → bool: whether this press is the second one (hud.gd owns the arming).
var second_press: Callable

var _caps: Dictionary = {}
var _gated: Array = []          # buttons that need something of the server
var _regions: Array = []


func label(text: String, hint: String = "", font_size: int = 0) -> Label:
	var l := Label.new()
	l.text = text
	if hint != "":
		l.set_meta(HINT_META, hint)
	if font_size > 0:
		l.add_theme_font_size_override("font_size", font_size)
	return l


## A label that takes the width it is given and cuts what is over. Not by clip_text: a clip region
## splits every canvas batch.
func line(text: String, hint: String = "", font_size: int = 0) -> Label:
	var l := label(text, hint, font_size)
	l.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	l.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	return l


## Text of several lines, broken at `width`.
func prose(text: String, width: float, font_size: int = SMALL) -> Label:
	var l := label(text, "", font_size)
	l.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	l.custom_minimum_size.x = width
	l.add_theme_color_override("font_color", XRTheme.MUTED)
	return l


func header(text: String) -> Label:
	var l := label(text, "", 24)
	l.add_theme_color_override("font_color", XRTheme.CYAN)
	return l


## What can be said on this page, in the words the grammar knows.
func say(phrases: String) -> Label:
	var l := line("Say  %s" % phrases, "Hold to talk, then say one of these (Settings › Voice & beat)", SMALL)
	l.name = "Say"
	l.add_theme_color_override("font_color", XRTheme.MUTED)
	return l


func page(gap: int = GAP) -> VBoxContainer:
	var p := VBoxContainer.new()
	p.add_theme_constant_override("separation", gap)
	return p


func row(row_name: String = "") -> HBoxContainer:
	var r := HBoxContainer.new()
	if row_name != "":
		r.name = row_name
	r.add_theme_constant_override("separation", GAP)
	return r


func grid(columns: int) -> GridContainer:
	var g := GridContainer.new()
	g.columns = columns
	g.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	g.add_theme_constant_override("h_separation", GAP)
	g.add_theme_constant_override("v_separation", GAP)
	return g


## A plain button. `then` is an action for the scene, or a Callable.
func button(text: String, then: Variant, hint: String, again: String = "") -> Button:
	return _wire(XRTheme.press_fire(Button.new()) as Button, text, then, hint, again)


## A button that shows a state (hud_state_button.gd).
func state(text: String, then: Variant, hint: String) -> StateButton:
	return _wire(XRTheme.press_fire(StateButton.new()) as StateButton, text, then, hint, "") as StateButton


func _wire(b: Button, text: String, then: Variant, hint: String, again: String) -> Button:
	b.text = text
	b.custom_minimum_size.y = BTN_H
	b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	b.set_meta(HINT_META, hint)
	b.set_meta(HINT_BASE_META, hint)
	var go: Callable = then if then is Callable else emit.bind(str(then))
	b.pressed.connect(func() -> void:
		if again == "" or bool(second_press.call(b, again)):
			go.call())
	if not (then is Callable):
		var cap: String = BackendCaps.cap_for_action(str(then))
		if cap != "":
			gate(b, cap)
	return b


## Name, −, value, +. Emits "<action>_minus" and "<action>_plus". The value is child "Value".
func stepper(row_name: String, action: String, text: String, hint: String) -> HBoxContainer:
	var r := row(row_name)
	r.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	r.add_child(line(text, hint))
	var minus := button("−", action + "_minus", "Less. " + hint)
	var value := label("…", hint)
	value.name = "Value"
	value.custom_minimum_size.x = 104
	value.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	value.add_theme_font_size_override("font_size", 24)
	var plus := button("+", action + "_plus", "More. " + hint)
	for b: Button in [minus, plus]:
		b.custom_minimum_size.x = BTN_H + 8
		b.size_flags_horizontal = Control.SIZE_FILL
	r.add_child(minus)
	r.add_child(value)
	r.add_child(plus)
	return r


## A list that may grow: content goes into `region.get_meta("scroll")`. The arrows show only when
## there is more than fits.
func scroll_region(height: int) -> HBoxContainer:
	var wrap := row()
	wrap.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var sc := ScrollContainer.new()
	sc.custom_minimum_size.y = height
	sc.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	sc.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	wrap.add_child(sc)
	var arrows := page()
	for spec: Array in [["▲", -SCROLL_STEP, "Scroll up"], ["▼", SCROLL_STEP, "Scroll down"]]:
		var by: int = spec[1]
		var b := button(spec[0], func() -> void: sc.scroll_vertical += by, spec[2])
		b.custom_minimum_size.x = BTN_H + 8
		arrows.add_child(b)
	wrap.add_child(arrows)
	wrap.set_meta("scroll", sc)
	wrap.set_meta("arrows", arrows)
	_regions.append(wrap)
	return wrap


## A scroll region with a column in it, returned as [region, column].
func scroll_list(height: int) -> Array:
	var region := scroll_region(height)
	var list := page(8)
	list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	(region.get_meta("scroll") as ScrollContainer).add_child(list)
	return [region, list]


## Deferred by its callers, so the panel may be gone by then.
func update_arrows() -> void:
	for wrap: Variant in _regions:
		if not is_instance_valid(wrap):
			return
		var sc: ScrollContainer = wrap.get_meta("scroll")
		if sc.get_child_count() > 0:
			(wrap.get_meta("arrows") as Control).visible = \
					sc.get_child(0).get_combined_minimum_size().y > sc.custom_minimum_size.y + 1.0


static func clear(list: Node) -> void:
	for c: Node in list.get_children():
		list.remove_child(c)
		c.queue_free()


# --- what the server offers ----------------------------------------------------------

## Greys `b` whenever the box in focus has a server without `cap`, and says so on it. Disabled,
## never hidden: every control stays where the wearer learnt it.
func gate(b: Button, cap: String) -> void:
	b.set_meta(CAP_META, cap)
	_gated.append(b)
	_apply_cap(b)


func set_caps(caps: Dictionary) -> void:
	_caps = caps.duplicate()
	_gated = _gated.filter(func(b: Variant) -> bool: return is_instance_valid(b))
	for b: Button in _gated:
		_apply_cap(b)


func supports(cap: String) -> bool:
	return BackendCaps.supports(_caps, cap)


func _apply_cap(b: Button) -> void:
	var ok: bool = supports(str(b.get_meta(CAP_META)))
	b.set_meta(HINT_META, str(b.get_meta(HINT_BASE_META, "")) if ok else BackendCaps.UNSUPPORTED_HINT)
	if b is StateButton:
		(b as StateButton).set_unavailable("" if ok else BackendCaps.UNSUPPORTED_SHORT)
	else:
		b.disabled = not ok
