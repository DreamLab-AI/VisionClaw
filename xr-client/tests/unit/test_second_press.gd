extends "res://tests/unit/xr_rig.gd"

# The second press counts from when the words that ask for it have been before the wearer's eyes
# (scripts/second_press.gd), in each of the four places that ask for one. The clock and the drawn
# frames stand still until the test moves them.

const HeldPress := preload("res://tests/unit/held_press.gd")
const SecondPress := preload("res://scripts/second_press.gd")
const RadialMenu := preload("res://scenes/RadialMenu.tscn")


# `press` presses; `count` says how often it has been acted on; `words` what the button says;
# `told` what the wearer can read.
func _it_counts_from_what_was_seen(what: Timer, press: Callable, count: Callable, words: Callable,
		told: Callable) -> void:
	var held: RefCounted = HeldPress.of(what)
	var plain: String = words.call()
	press.call()
	assert_ne(words.call(), plain, "it asks")
	assert_false(str(told.call()).contains(SecondPress.TOO_SOON), "a first press is not early")
	held.ms += 3 * SecondPress.MIN_GAP_MS
	press.call()
	assert_eq(count.call(), 0, "the picture stood still: nobody has read it")
	assert_string_contains(str(told.call()), SecondPress.TOO_SOON, "and it says so")
	held.draw(SecondPress.SEEN_FRAMES - 1)
	held.ms += SecondPress.MIN_GAP_MS
	press.call()
	assert_eq(count.call(), 0, "one frame is not in the lenses yet")
	held.draw(1)
	press.call()
	assert_eq(count.call(), 0, "it is read from here on")
	held.ms += SecondPress.MIN_GAP_MS - 1
	press.call()
	assert_eq(count.call(), 0, "too soon, and the gap starts again")
	held.ms += SecondPress.MIN_GAP_MS - 1
	press.call()
	assert_eq(count.call(), 0, "so that quick presses do not add up")
	assert_ne(words.call(), plain, "it still asks")
	held.ms += SecondPress.MIN_GAP_MS
	press.call()
	assert_eq(count.call(), 1)
	assert_eq(words.call(), plain, "and is done asking")


func _shared_button(scene: Node3D) -> Button:
	for b: Node in scene.hud.find_children("*", "Button", true, false):
		if (b as Button).text.begins_with("Reset layout"):
			return b
	return null


func test_on_a_decision() -> void:
	var scene: Node3D = await _make_scene()
	(scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).current = true
	(scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).position = Vector3(0.0, 1.6, 0.0)
	scene.summon_hud()
	var c: Array = await _open_case(scene)
	scene.hud.decisions._card_shown_ms -= scene.hud.decisions.CARD_SETTLE_MS
	var decided := []
	scene.hud.decision_submitted.connect(func(_id: String, what: String) -> void: decided.append(what))
	_it_counts_from_what_was_seen(scene.hud.decisions._confirm, c[0].pressed.emit, decided.size, func() -> String: return c[0].text,
			func() -> String: return scene.hud._notice_text)
	await _free(scene)


func test_on_a_button_that_acts_for_everyone() -> void:
	var scene: Node3D = await _make_scene()
	var said := []
	scene.hud.control_pressed.connect(func(a: String) -> void: said.append(a))
	var b := _shared_button(scene)
	_it_counts_from_what_was_seen(scene.hud._shared_press, b.pressed.emit, said.size, func() -> String: return b.text,
			func() -> String: return scene.hud._notice_text)
	await _free(scene)


func test_on_the_connection_panel() -> void:
	var scene: Node3D = await _make_scene()
	var panel: PanelContainer = scene._guide.panel
	var held: RefCounted = HeldPress.of(panel._twice)
	var trusted := []
	panel.trusted.connect(func(p: Dictionary) -> void: trusted.append(p))
	panel.trusted.disconnect(scene._guide._on_trusted)
	panel.show_first_use({"kind": "first_use", "authority": "h:1", "certificate": {"fingerprint": "AB:".repeat(31) + "CD"}})
	held.ms += panel.SETTLE_MS
	var b: Button = panel._buttons.get_children().filter(func(n: Button) -> bool: return n.text == "Trust this server")[0]
	_it_counts_from_what_was_seen(panel._twice, b.pressed.emit, trusted.size, func() -> String: return b.text,
			func() -> String: return panel._body.text)
	await _free(scene)


func test_on_the_node_menu() -> void:
	var menu: Node3D = RadialMenu.instantiate()
	add_child(menu)
	await get_tree().process_frame
	var fired := []
	menu.item_selected.connect(func(a: String) -> void: fired.append(a))
	menu.open([{"slot": "right", "label": "Arrange", "action": "a", "again": func() -> String: return "Press again"}], Vector3.ZERO, "Violet Gate")
	_it_counts_from_what_was_seen(menu._again_press, menu._on_button_pressed.bind(0), fired.size, func() -> String: return menu._buttons[0].text,
			func() -> String: return SecondPress.TOO_SOON if menu._buttons[0].text.ends_with(SecondPress.TOO_SOON_SHORT) else "")
	menu.queue_free()
	await get_tree().process_frame


# Without a test's hold it is the engine's own frames that are counted, and its clock.
func test_it_looks_at_real_frames_and_the_real_clock() -> void:
	var p := SecondPress.new()
	add_child(p)
	assert_eq(p.frames_drawn.call(), Engine.get_frames_drawn())
	assert_between(int(p.clock_ms.call()), Time.get_ticks_msec() - 50, Time.get_ticks_msec())
	assert_false(p.is_processing(), "it costs nothing while nothing waits")
	p.press("a")
	assert_true(p.is_processing())
	assert_almost_eq(p.time_left, SecondPress.LAPSE_SEC, 0.5)
	p.forget()
	assert_false(p.is_processing())
	assert_null(p.what)
	p.queue_free()


func test_nothing_waits_twice() -> void:
	var p := SecondPress.new()
	add_child(p)
	var a := Button.new()
	var b := Button.new()
	a.text = "A"
	b.text = "B"
	assert_false(p.press_button(a, "again"))
	HeldPress.of(p).seen()
	assert_false(p.press_button(b, "again"), "a first press of its own")
	assert_eq([a.text, b.text], ["A", "again"])
	b.free()
	p.forget()
	assert_null(p.what, "a button that has gone is no matter")
	a.free()
	p.queue_free()


# ADR-2263 decision 7: a press that does not count says why, not only a second one.
func test_a_press_on_a_card_or_a_screen_just_opened_says_why_it_did_not_count() -> void:
	var scene: Node3D = await _make_scene()
	(scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).current = true
	scene.summon_hud()
	var c: Array = await _open_case(scene)
	c[0].pressed.emit()
	assert_string_contains(scene.hud._notice_text, SecondPress.TOO_SOON, "the card")
	var panel: PanelContainer = scene._guide.panel
	panel.show_first_use({"kind": "first_use", "authority": "h:1", "certificate": {"fingerprint": "AB:".repeat(31) + "CD"}})
	var b: Button = panel._buttons.get_children().filter(func(n: Button) -> bool: return n.text == "Trust this server")[0]
	b.pressed.emit()
	b.pressed.emit()
	assert_eq(panel._body.text.count(SecondPress.TOO_SOON), 1, "the screen, and once")
	await _free(scene)
