class_name RadialMenu
extends Node3D

## A menu in the scene: at a node a wheel, elsewhere a list. A MeshInstance3D quad shows a
## SubViewport with the buttons; the scene feeds the ray in through `pointer_input`, as it does
## for the panel.
##
## Wheel: an item with a "slot" stands in that fixed place, whatever else is on offer, so that the
## hand learns where it is. The name of the node hangs below the middle, whole, so that the node itself stays in
## sight. List: items without a
## slot are lines of the menu's full width, a page at a time.

## Emitted when an item is chosen, after the menu has closed. `action` is the item's.
signal item_selected(action: String)

const XRTheme := preload("res://scripts/xr_theme.gd")
const RenderOnDemand := preload("res://scripts/hud_render_on_demand.gd")

## Same layer as the panel: above the node halos (1), the depth-ignoring memory route (10) and
## the held aim rays (15). It skips the depth test, so no node covers what the wearer is about to
## press. Mirrors memory_route.rs OVERLAY_RENDER_PRIORITY.
const OVERLAY_RENDER_PRIORITY := 20

## The wheel's places, by their middle on the 1024 px square. The scene shows the square at 36
## degrees, so a button is 11 degrees wide and 4.6 high, and its letters 1.3.
const SLOTS := {
	"top": Vector2(512, 90), "upper_right": Vector2(850, 262), "right": Vector2(850, 512),
	"lower_right": Vector2(850, 762), "bottom": Vector2(512, 934), "lower_left": Vector2(174, 762),
	"left": Vector2(174, 512), "upper_left": Vector2(174, 262),
}
const SLOT_SIZE := Vector2(332, 130)
const SLOT_FONT := 36
## The name's card hangs below the middle, where the node is, and is as tall as the name.
const NAME_TOP := 586.0
## A tip on the card, pointing up at the node.
const TIP: PackedVector2Array = [Vector2(512, 556), Vector2(536, 588), Vector2(488, 588)]
const NAME_W := 316.0
const NAME_LINES := 6
const NAME_MARGIN := 14.0
const LONE_SIZE := Vector2(480, 140)
const LINE_H := 104.0
const LINE_GAP := 12.0
const LINE_FONT := 38
const LINES := 6
const EDGE := 24.0
const SecondPress := preload("res://scripts/second_press.gd")

var _items: Array = []               # [{label, action, slot?, why?, again?}]
var _buttons: Array[Button] = []     # one per item on show, in their order
var _page: int = 0
var _title: String = ""
var _click_was_down: bool = false
# An item with "again" acts on a second press (ADR-2263); this holds its action after the first.
var _again_press := SecondPress.new()
var _too_soon: bool = false          # the second press came before the words were read
var _armed: bool = false             # the trigger has been seen up since the menu opened
var _last_pointer_pos: Vector2 = Vector2.ZERO
var _debug: bool = false
var _plate: Panel = null
var _name: Label = null
var _tip: Polygon2D = null

@onready var _viewport: SubViewport = $MenuViewport
@onready var _items_root: Control = $MenuViewport/MenuControl/Items


## Traces each press (graph_scene.gd QB_DEBUG).
func set_debug(on: bool) -> void:
	_debug = on


func _ready() -> void:
	# Drawn again only when it changes: a still or closed menu costs its canvas nothing.
	RenderOnDemand.attach(_viewport)
	($MenuPanel.material_override as StandardMaterial3D).albedo_texture = _viewport.get_texture()
	XRTheme.lay_over($MenuPanel.material_override as StandardMaterial3D, OVERLAY_RENDER_PRIORITY)
	# It takes every press aimed at it, wherever the panel stands, so it is drawn over it.
	$MenuPanel.sorting_offset = 100.0
	$MenuViewport/MenuControl.theme = XRTheme.create()
	_plate = Panel.new()
	_plate.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_name = Label.new()
	_name.name = "Title"
	_name.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_name.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_name.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_name.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_tip = Polygon2D.new()
	_tip.polygon = TIP
	_tip.color = XRTheme.CYAN
	$MenuViewport/MenuControl.add_child(_tip)
	$MenuViewport/MenuControl.add_child(_plate)
	$MenuViewport/MenuControl.add_child(_name)
	for under: Control in [_name, _plate]:
		$MenuViewport/MenuControl.move_child(under, 0)
	_again_press.too_soon.connect(func() -> void: _too_soon = true)
	_again_press.forgotten.connect(func() -> void:
		_too_soon = false
		if visible and is_wheel():
			refresh(_items))
	add_child(_again_press)
	visible = false


## Opens at `world_pos` with `items` (see the top) under `title`.
func open(items: Array, world_pos: Vector3, title: String = "") -> void:
	_again_press.forget()
	_items = items
	_title = title
	_page = 0
	global_position = world_pos
	_click_was_down = false
	# A trigger already held when the menu appears must not press what is under the ray.
	if not visible:
		_armed = false
	_build()
	visible = true


## New words for the items of the wheel that is open, without taking a button from under a press.
func refresh(items: Array) -> void:
	if not visible or not is_wheel() or items.size() != _items.size():
		return
	_items = items
	for i: int in items.size():
		_dress(_buttons[i], items[i])


func is_wheel() -> bool:
	return not _items.is_empty() and (_items[0] as Dictionary).has("slot")


## Safe to call when already closed. A press still held (this runs in a button's own handler) is
## released first, so that the canvas does not keep it for the next opening.
func close() -> void:
	if _click_was_down:
		_push_mouse(_last_pointer_pos, false)
		_click_was_down = false
	visible = false


## `px` is where the ray is on the quad, 0 to 1 rightwards and downwards; `click` whether the
## trigger is down. Its rising edge presses (ADR-2033).
func pointer_input(px: Vector2, click: bool) -> void:
	if not visible:
		return
	var pos := px * Vector2(_viewport.size)
	_last_pointer_pos = pos
	var motion := InputEventMouseMotion.new()
	motion.position = pos
	motion.global_position = pos
	_viewport.push_input(motion)
	if not click:
		_armed = true
	# Recorded before the dispatch: a press runs the button's handler at once, and the close()
	# it calls must know there is a press to release.
	var was_down := _click_was_down
	_click_was_down = click and (was_down or _armed)
	if _click_was_down and not was_down:
		_push_mouse(pos, true)
	elif was_down and not _click_was_down:
		_push_mouse(pos, false)


func _push_mouse(pos: Vector2, pressed: bool) -> void:
	var ev := InputEventMouseButton.new()
	ev.button_index = MOUSE_BUTTON_LEFT
	ev.pressed = pressed
	ev.position = pos
	ev.global_position = pos
	_viewport.push_input(ev)


func _build() -> void:
	for c: Node in _items_root.get_children():
		_items_root.remove_child(c)
		c.queue_free()
	_buttons.clear()
	_name.text = _title
	if is_wheel():
		var inner: float = NAME_W - 2.0 * NAME_MARGIN
		var tall: float = _name.get_theme_font("font").get_multiline_string_size(_title, HORIZONTAL_ALIGNMENT_CENTER,
				inner, _name.get_theme_font_size("font_size"), NAME_LINES).y
		var card := Rect2(512.0 - NAME_W * 0.5, NAME_TOP, NAME_W, tall + 2.0 * NAME_MARGIN)
		_place(_plate, card)
		_place(_name, card.grow(-NAME_MARGIN))
		_name.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		_name.max_lines_visible = NAME_LINES
		for item: Dictionary in _items:
			_add(item, Rect2(SLOTS[item["slot"]] - SLOT_SIZE * 0.5, SLOT_SIZE), SLOT_FONT)
	elif _items.size() == 1:
		var middle := Vector2(_viewport.size) * 0.5
		_place(_plate, Rect2())
		_place(_name, Rect2(middle.x - 460.0, middle.y - 220.0, 920.0, 130.0))
		_name.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		_add(_items[0], Rect2(middle - LONE_SIZE * 0.5, LONE_SIZE), LINE_FONT)
	else:
		_build_list()
	_tip.visible = is_wheel() and _title != ""
	_plate.visible = (is_wheel() and _title != "") or _items.size() > 1


func _build_list() -> void:
	var wide: float = float(_viewport.size.x) - 2.0 * EDGE
	var pages: int = ceili(float(_items.size()) / LINES)
	var on_page: Array = _items.slice(_page * LINES, (_page + 1) * LINES)
	var tall: float = EDGE * 2.0 + (on_page.size() + 2) * (LINE_H + LINE_GAP) - LINE_GAP
	# From the middle outwards, so that a short list is where the ray already points.
	var top: float = (float(_viewport.size.y) - tall) * 0.5
	_place(_plate, Rect2(0.0, top, float(_viewport.size.x), tall))
	var y: float = top + EDGE
	_place(_name, Rect2(EDGE + 8.0, y, wide - 16.0, LINE_H))
	_name.horizontal_alignment = HORIZONTAL_ALIGNMENT_LEFT
	_name.max_lines_visible = 2
	for item: Dictionary in on_page:
		y += LINE_H + LINE_GAP
		var b := _add(item, Rect2(EDGE, y, wide, LINE_H), LINE_FONT)
		b.alignment = HORIZONTAL_ALIGNMENT_LEFT
	y += LINE_H + LINE_GAP
	var third: float = (wide - 2.0 * LINE_GAP) / 3.0
	for spec: Array in [["← Back", 0, _page > 0, func() -> void: _turn(-1)],
			["Close", 1, true, close],
			["More →", 2, _page + 1 < pages, func() -> void: _turn(1)]]:
		if pages == 1 and spec[1] != 1:
			continue
		var b := _button(spec[0], Rect2(EDGE + spec[1] * (third + LINE_GAP), y, third, LINE_H), LINE_FONT)
		b.disabled = not spec[2]
		b.pressed.connect(spec[3])


# Deferred: the button being pressed is one of those replaced.
func _turn(by: int) -> void:
	_page += by
	_build.call_deferred()


func _place(c: Control, r: Rect2) -> void:
	c.position = r.position
	c.size = r.size


func _button(text: String, r: Rect2, font: int) -> Button:
	var b := XRTheme.press_fire(Button.new()) as Button
	b.text = text
	b.clip_text = true
	b.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	b.focus_mode = Control.FOCUS_NONE
	b.add_theme_font_size_override("font_size", font)
	_items_root.add_child(b)
	_place(b, r)
	return b


func _add(item: Dictionary, r: Rect2, font: int) -> Button:
	var b := _button("", r, font)
	var at: int = _buttons.size()
	_buttons.append(b)
	_dress(b, item)
	b.pressed.connect(func() -> void: _on_button_pressed(at))
	return b


func _dress(b: Button, item: Dictionary) -> void:
	var why: String = str(item.get("why", ""))
	var label: String = str(item["label"])
	if _again_press.what == str(item["action"]) and _again(item) != "":
		label = _again(item)
		if _too_soon:  # the menu has no line of its own to say it on
			# Who it is for stays on the button; only the asking line gives way.
			var kept: String = "for everyone" if label.ends_with("\nfor everyone") else label.get_slice("\n", 0)
			label = "%s\n%s" % [kept, SecondPress.TOO_SOON_SHORT]
	b.text = label if why == "" else "%s\n— %s" % [label.get_slice("\n", 0), why]
	b.disabled = why != ""


func _on_button_pressed(at: int) -> void:
	var item: Dictionary = _items[_page * LINES + at if not is_wheel() else at]
	var action: String = str(item["action"])
	if _debug:
		print("[QB] RadialMenu button pressed action='%s'" % action)
	if _again(item) != "" and not _again_press.press(action):
		_dress(_buttons[at], item)
		return
	# Closed first: what is chosen may open another menu here.
	close()
	item_selected.emit(action)


func _again(item: Dictionary) -> String:
	return str((item["again"] as Callable).call()) if item.has("again") else ""
