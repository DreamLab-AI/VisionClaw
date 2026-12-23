extends "res://addons/gut/test.gd"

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
