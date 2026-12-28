extends "res://addons/gut/test.gd"
const HeldPress := preload("res://tests/unit/held_press.gd")

const SecondPress := preload("res://scripts/second_press.gd")
# ADR-2033: the radial menu is driven by a wand ray, so its buttons fire on the
# press edge. These drive the real scene's SubViewport through pointer_input().

const CENTRE := Vector2(0.5, 0.5)  # a lone item sits dead centre
const CORNER := Vector2(0.02, 0.02)  # no button there

var _fired: Array[String] = []


# GraphScene with a scripted trigger: headless controllers are never active.
class ScriptedTriggerScene:
	extends "res://scripts/graph_scene.gd"
	var triggers: Dictionary = {}

	func _controller_trigger(controller: XRController3D) -> float:
		return float(triggers.get(controller, 0.0))

	func _hand_tracked(controller: XRController3D) -> bool:
		return controller != null


func _open_menu() -> Node3D:
	_fired.clear()
	var menu: Node3D = (load("res://scenes/RadialMenu.tscn") as PackedScene).instantiate()
	add_child_autofree(menu)
	menu.item_selected.connect(func(action: String) -> void: _fired.append(action))
	await _reopen(menu)
	return menu


func _reopen(menu: Node3D) -> void:
	menu.open([{"label": "One", "action": "one"}], Vector3.ZERO)
	await get_tree().process_frame
	await get_tree().process_frame


func test_every_button_is_press_fire() -> void:
	var menu: Node3D = await _open_menu()
	assert_eq(menu._buttons.size(), 1, "one item, one button")
	for b: Button in menu._buttons:
		assert_eq(b.action_mode, BaseButton.ACTION_MODE_BUTTON_PRESS, "fires on press")


func test_a_press_fires_once_and_the_release_does_not_fire_again() -> void:
	var menu: Node3D = await _open_menu()
	menu.pointer_input(CENTRE, false)
	assert_eq(_fired, [] as Array[String], "hovering selects nothing")
	menu.pointer_input(CENTRE, true)
	assert_eq(_fired, ["one"] as Array[String], "the press selects")
	menu.pointer_input(CENTRE, true)
	menu.pointer_input(CENTRE, false)
	assert_eq(_fired, ["one"] as Array[String], "holding and releasing add nothing")


func test_a_release_that_drifts_off_the_button_keeps_the_selection() -> void:
	var menu: Node3D = await _open_menu()
	menu.pointer_input(CENTRE, false)
	menu.pointer_input(CENTRE, true)
	menu.pointer_input(CORNER, false)
	assert_eq(_fired, ["one"] as Array[String], "the trigger's jolt does not cancel the click")


func test_a_trigger_already_held_when_the_menu_opens_selects_nothing() -> void:
	var menu: Node3D = await _open_menu()
	menu.pointer_input(CENTRE, true)
	menu.pointer_input(CENTRE, true)
	assert_eq(_fired, [] as Array[String], "a held trigger is not a press on the menu")
	menu.pointer_input(CENTRE, false)
	menu.pointer_input(CENTRE, true)
	assert_eq(_fired, ["one"] as Array[String], "the next pull is")


func test_repopulating_an_open_menu_keeps_the_next_pull() -> void:
	var menu: Node3D = await _open_menu()
	menu.pointer_input(CENTRE, false)
	await _reopen(menu)
	menu.pointer_input(CENTRE, true)
	assert_eq(_fired, ["one"] as Array[String], "a repopulated ring takes the pull at once")


func test_a_reopened_menu_is_not_left_pressed() -> void:
	var menu: Node3D = await _open_menu()
	menu.pointer_input(CENTRE, false)
	menu.pointer_input(CENTRE, true)
	assert_false(menu.visible, "a selection closes the menu")
	await _reopen(menu)
	menu.pointer_input(CENTRE, false)
	assert_eq(_fired, ["one"] as Array[String], "reopening selects nothing")
	menu.pointer_input(CENTRE, true)
	assert_eq(_fired, ["one", "one"] as Array[String], "the reopened menu takes a fresh pull")


# The press closes the menu with the trigger still down. Until it is let go, that
# hand must not press the HUD or grab a node behind the menu.
func test_a_menu_click_keeps_the_hand_until_the_trigger_is_released() -> void:
	var scene := ScriptedTriggerScene.new()
	autofree(scene)
	var hand := XRController3D.new()
	autofree(hand)
	scene.right_controller = hand
	scene._update_presses()  # the trigger is seen up first
	scene.triggers[hand] = 0.9
	scene._update_presses()
	scene._set_claim(1, "radial")
	scene._arbitrate_pointers()
	assert_eq(scene._radial_owner, hand, "the HUD yields the hand that clicked the menu")
	scene.triggers[hand] = 0.5
	scene._update_presses()
	scene._arbitrate_pointers()
	assert_eq(scene._radial_owner, hand, "a slack trigger is still held")
	scene.triggers[hand] = 0.1
	scene._update_presses()
	scene._arbitrate_pointers()
	assert_null(scene._radial_owner, "letting go returns the hand")
	assert_eq(scene._trigger_claim[1], "", "and ends the claim")


# --- the wheel: fixed places ---------------------------------------------------

func _wheel(menu: Node3D, items: Array) -> void:
	menu.open(items, Vector3.ZERO, "The Gate at the End of a Long Harbour Wall")
	await get_tree().process_frame


func test_an_action_keeps_its_place_whatever_else_is_offered() -> void:
	var menu: Node3D = await _open_menu()
	await _wheel(menu, [{"slot": "top", "label": "Open page", "action": "p"}, {"slot": "bottom", "label": "Close", "action": "close"}])
	var at: Vector2 = menu._buttons[1].position
	await _wheel(menu, [{"slot": "bottom", "label": "Close", "action": "close"}])
	assert_eq(menu._buttons[0].position, at)


func test_the_places_do_not_touch_and_the_node_in_the_middle_stays_in_sight() -> void:
	var menu: Node3D = await _open_menu()
	var items: Array = menu.SLOTS.keys().map(func(s: String) -> Dictionary: return {"slot": s, "label": s, "action": s})
	await _wheel(menu, items)
	var rects: Array = menu._buttons.map(func(b: Button) -> Rect2: return Rect2(b.position, b.size))
	rects.append(Rect2(menu._plate.position, menu._plate.size))
	# The node is where the ray opened the menu: 2.4 degrees round it are left free.
	rects.append(Rect2(512.0 - 68.0, 512.0 - 68.0, 136.0, 136.0))
	for i: int in rects.size():
		assert_true(Rect2(0, 0, 1024, 1024).encloses(rects[i]))
		for j: int in i:
			assert_false(rects[i].intersects(rects[j]), "%d and %d" % [i, j])


func test_the_name_s_card_is_as_tall_as_the_name() -> void:
	var menu: Node3D = await _open_menu()
	var one: Array = [{"slot": "bottom", "label": "Close", "action": "close"}]
	menu.open(one, Vector3.ZERO, "Gate")
	var short: float = menu._plate.size.y
	menu.open(one, Vector3.ZERO, "The Gate at the End of a Long Harbour Wall")
	assert_gt(menu._plate.size.y, short * 1.5)
	assert_lte(short, 80.0)
	menu.open(one, Vector3.ZERO, "word ".repeat(80))
	assert_lt(menu._plate.position.y + menu._plate.size.y, menu._buttons[0].position.y, "and never over Close")


func test_what_cannot_be_had_says_why_and_takes_no_press() -> void:
	var menu: Node3D = await _open_menu()
	await _wheel(menu, [{"slot": "bottom", "label": "Pin here\nfor everyone", "action": "pin:1", "why": "not your role"}])
	assert_eq(menu._buttons[0].text, "Pin here\n— not your role")
	var px: Vector2 = menu.SLOTS["bottom"] / 1024.0
	menu.pointer_input(px, false)
	menu.pointer_input(px, true)
	assert_eq(_fired, [] as Array[String])
	menu.pointer_input(px, false)
	menu.refresh([{"slot": "bottom", "label": "Unpin", "action": "unpin:1"}])
	menu.pointer_input(px, true)
	assert_eq(_fired, ["unpin:1"] as Array[String], "refreshed in place")


# --- the list ------------------------------------------------------------------

func test_a_long_list_is_turned_a_page_at_a_time_with_whole_names() -> void:
	var menu: Node3D = await _open_menu()
	menu.open(range(8).map(func(i: int) -> Dictionary: return {"label": "Name %d" % i, "action": "n%d" % i}), Vector3.ZERO, "Go to")
	assert_eq(menu._buttons.size(), 6)
	var more: Button = menu._items_root.get_children().filter(func(b: Button) -> bool: return b.text == "More →")[0]
	more.pressed.emit()
	await get_tree().process_frame
	assert_eq(menu._buttons.map(func(b: Button) -> String: return b.text), ["Name 6", "Name 7"])
	menu._buttons[1].pressed.emit()
	assert_eq(_fired, ["n7"] as Array[String])


# Arrange round it, for all, while somebody else is in the room.
func test_an_item_for_everyone_waits_for_a_second_press() -> void:
	var menu: Node3D = await _open_menu()
	menu.open([{"slot": "right", "label": "Arrange", "action": "a", "again": func() -> String: return "Press again"}], Vector3.ZERO, "Violet Gate")
	menu._on_button_pressed(0)
	assert_true(menu.visible)
	assert_eq(menu._buttons[0].text, "Press again")
	menu._on_button_pressed(0)
	assert_eq(_fired, [] as Array[String], "one press that bounced")
	var told := "Press again\n" + SecondPress.TOO_SOON_SHORT
	assert_eq(menu._buttons[0].text, told, "and is told why it did not count")
	menu.refresh([{"slot": "right", "label": "Arrange", "action": "a", "again": func() -> String: return "Press again"}])
	assert_eq(menu._buttons[0].text, told, "news of the relations does not undo it")
	HeldPress.of(menu._again_press).seen(1000)
	menu._on_button_pressed(0)
	assert_eq(_fired, ["a"] as Array[String])
	menu.open([{"slot": "right", "label": "Arrange", "action": "a", "again": func() -> String: return "Press again"}], Vector3.ZERO, "Violet Gate")
	menu._on_button_pressed(0)
	menu._again_press.forget()
	assert_eq(menu._buttons[0].text, "Arrange", "in time it is forgotten")
	menu.open([{"slot": "right", "label": "Arrange", "action": "a", "again": func() -> String: return ""}], Vector3.ZERO, "Violet Gate")
	menu._on_button_pressed(0)
	assert_eq(_fired, ["a", "a"] as Array[String], "alone, one press is enough")


func test_a_press_too_soon_still_says_it_is_for_everyone() -> void:
	var menu: Node3D = (load("res://scenes/RadialMenu.tscn") as PackedScene).instantiate()
	add_child_autofree(menu)
	menu.open([{"slot": "right", "label": "Arrange", "action": "a",
		"again": func() -> String: return "Press again:\nfor everyone"}], Vector3.ZERO, "Violet Gate")
	menu._on_button_pressed(0)
	menu._on_button_pressed(0)
	assert_eq(menu._buttons[0].text, "for everyone\n" + SecondPress.TOO_SOON_SHORT)
