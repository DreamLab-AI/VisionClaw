extends "res://addons/gut/test.gd"
const BackendCaps := preload("res://scripts/backend_caps.gd")
const HeldPress := preload("res://tests/unit/held_press.gd")

# The panel's pages: one at a time, a hint on every control, every state in words, and what a
# server cannot do said on the control itself.

const TABS := "HudViewport/HudControl/Root/Tabs"
const TABBAR := "HudViewport/HudControl/Root/TabBar"
const HudIa := preload("res://scripts/hud_ia.gd")
const Legend := preload("res://scripts/hud_legend.gd")


func _make_hud() -> Node3D:
	var packed: PackedScene = load("res://scenes/HUD.tscn")
	var hud: Node3D = packed.instantiate()
	add_child(hud)
	# Two frames so the SubViewport lays out the built Control tree.
	await get_tree().process_frame
	await get_tree().process_frame
	return hud


func _page(hud: Node3D, id: String) -> Control:
	return hud.get_node("%s/%s" % [TABS, hud.page_node_name(id)])


func test_the_panel_opens_on_what_is_in_view() -> void:
	var hud: Node3D = await _make_hud()
	assert_eq(hud.active_page(), "view")
	assert_true(_page(hud, "view").visible)
	hud.queue_free()
	await get_tree().process_frame


func test_show_page_shows_exactly_one() -> void:
	var hud: Node3D = await _make_hud()
	for id: String in HudIa.page_ids():
		hud.show_page(id)
		var up: Array = HudIa.page_ids().filter(func(o: String) -> bool: return _page(hud, o).visible)
		assert_eq(up, [id])
	hud.show_page("no such page")
	assert_eq(hud.active_page(), HudIa.page_ids()[-1], "an unknown page changes nothing")
	hud.queue_free()
	await get_tree().process_frame


func test_every_button_and_tab_has_a_hint() -> void:
	var hud: Node3D = await _make_hud()
	var missing: Array[String] = []
	# Tabs + tab bar AND the overlay panels (Document / Intervention) — every
	# interactive control anywhere in the panel must carry a hint.
	for path in [TABS, TABBAR, "HudViewport/HudControl/Root/Actions",
			"HudViewport/HudControl/DocumentPanel",
			"HudViewport/HudControl/InterventionPanel"]:
		var root: Node = hud.get_node_or_null(path)
		if root != null:
			_collect_hintless(root, missing)
	assert_eq(missing.size(), 0, "every interactive control carries a 'hint' meta; missing: %s" % str(missing))
	hud.queue_free()
	await get_tree().process_frame


# Recurse the WHOLE subtree (recursion is outside the interactive-check, so it
# descends plain containers too), flagging any Button that
# lacks a "hint" meta.
func _collect_hintless(root: Node, out: Array) -> void:
	for n in root.get_children():
		if (n is Button) and not n.has_meta("hint"):
			out.append(String(n.name))
		_collect_hintless(n, out)


func test_hint_resolution_defaults_when_nothing_hovered() -> void:
	var hud: Node3D = await _make_hud()
	# No synthetic pointer pushed → nothing hovered → default hint.
	assert_eq(hud._resolve_hint(), "")
	assert_eq(hud._resting_hint(), "Point at a control to read what it does")
	hud.queue_free()
	await get_tree().process_frame


func test_public_api_and_signals_preserved() -> void:
	var hud: Node3D = await _make_hud()
	for m in ["set_control_values", "set_control_states", "set_fold_state", "set_query_preview",
			"hide_query_preview", "show_document", "hide_document", "show_case", "forget_case",
			"set_dwell_charge", "set_avatar_count", "flash_notice",
			"configure_intervention", "_on_connection_status"]:
		assert_true(hud.has_method(m), "public method preserved: %s" % m)
	for s in ["join_requested", "mute_toggled", "decision_submitted", "case_decided",
			"control_pressed", "query_execute_pressed", "query_clear_pressed"]:
		assert_true(hud.has_signal(s), "signal preserved: %s" % s)
	hud.queue_free()
	await get_tree().process_frame


func test_control_button_emits_named_action() -> void:
	var hud: Node3D = await _make_hud()
	watch_signals(hud)
	var reset := _find_button(_page(hud, "arrange"), "Reset layout")
	assert_not_null(reset, "on Layout › Arrange")
	if reset != null:
		reset.pressed.emit()
		assert_signal_not_emitted(hud, "control_pressed", "it asks first")
		assert_string_contains(reset.text, "Press again")
		HeldPress.of(hud._shared_press).seen(1000)  # past the bounce of one trigger pull
		reset.pressed.emit()
		assert_signal_emitted_with_parameters(hud, "control_pressed", ["reset_layout"])
	hud.queue_free()
	await get_tree().process_frame


func _find_button(root: Node, text: String) -> Button:
	for n in root.get_children():
		if n is Button and (n as Button).text == text:
			return n
		var found := _find_button(n, text)
		if found != null:
			return found
	return null


func test_populations_flip_and_say_so() -> void:
	var hud: Node3D = await _make_hud()
	watch_signals(hud)
	for pair: Array in [["knowledge", "Knowledge"], ["ontology", "Ontology"], ["agent", "Agents"]]:
		var b: Button = _find_button(_page(hud, "view"), pair[1])
		assert_not_null(b, pair[1])
		assert_eq(b.state_text(), "☑ On", "shown at first")
		b.pressed.emit()
		assert_signal_emitted_with_parameters(hud, "control_pressed", ["type_toggle:%s:0" % pair[0]])
		assert_eq(b.state_text(), "☐ Off")
		hud.set_type_visible(pair[0], true)
		assert_eq(b.state_text(), "☑ On", "as when it is changed by voice")
	hud.queue_free()
	await get_tree().process_frame


# On, off and not available differ by a sign and a word, not only by colour.
func test_one_look_for_on_off_and_not_available() -> void:
	var b := preload("res://scripts/hud_state_button.gd").new()
	add_child_autofree(b)
	b.text = "Thing"
	b.show_on(true)
	assert_eq(b.state_text(), "☑ On")
	b.show_on(false)
	assert_eq(b.state_text(), "☐ Off")
	b.set_unavailable("not on this headset")
	assert_eq([b.state_text(), b.disabled], ["— not on this headset", true])
	b.set_unavailable("")
	assert_eq([b.state_text(), b.disabled], ["☐ Off", false], "and what it was before")


# Colour key tab: a legend of the live palette. Every row carries a "key" meta
# (its label) + a hover hint and at least one swatch; the agent-status rows reuse
# the Swarm roster LUT so the two can never drift apart.
func test_key_tab_lists_swatch_rows() -> void:
	var hud: Node3D = await _make_hud()
	var page: Control = _page(hud, "legend")
	var rows: Array = []
	_collect_key_rows(page, rows)
	assert_gte(rows.size(), 18, "one key row per legend entry")
	var labels: Array = []
	for r: Node in rows:
		labels.append(String(r.get_meta("key")))
		assert_true(r.has_meta("hint"), "key row '%s' carries a hover hint" % r.get_meta("key"))
		assert_gte(_swatch_count(r), 1, "key row '%s' has a swatch" % r.get_meta("key"))
	for expected in ["Community hue", "Query mark ?v1…?v8", "Working", "Create (widens in)", "Delete (implodes)", "Subclass-of", "Ray firing"]:
		assert_has(labels, expected, "key lists '%s'" % expected)
	var blocked: Node = _key_row(rows, "Blocked / error")
	assert_not_null(blocked, "blocked row present")
	if blocked != null:
		assert_eq(_first_swatch(blocked).color, Legend.SWARM_STATUS_COLORS[2], "blocked swatch = roster LUT")
	# Palette helpers are deterministic and opaque, like the Rust originals.
	assert_eq(Legend.community_swatch(3), Legend.community_swatch(3), "community swatch deterministic")
	assert_ne(Legend.community_swatch(1), Legend.community_swatch(2), "communities differ")
	assert_eq(Legend.query_swatch(0), Legend.query_swatch(8), "query palette cycles at 8")
	assert_eq(Legend.query_swatch(1).a, 1.0, "query swatch opaque")
	hud.queue_free()
	await get_tree().process_frame


func _collect_key_rows(root: Node, out: Array) -> void:
	for n in root.get_children():
		if n.has_meta("key"):
			out.append(n)
		_collect_key_rows(n, out)


func _swatch_count(row: Node) -> int:
	var c := 0
	for n in row.get_children():
		if n is ColorRect:
			c += 1
	return c


func _first_swatch(row: Node) -> ColorRect:
	for n in row.get_children():
		if n is ColorRect:
			return n
	return null


func _key_row(rows: Array, label: String) -> Node:
	for r: Node in rows:
		if String(r.get_meta("key")) == label:
			return r
	return null


# A flashed notice takes over the bottom strip (every tab) and then hands it back
# to the hover hints once it expires.
func test_flash_notice_overrides_hint_then_expires() -> void:
	var hud: Node3D = await _make_hud()
	var bar: Label = hud.get_node("HudViewport/HudControl/Root/Actions/HintBar")
	var now: Array[int] = [1000]         # a slow machine must not outlast the notice, nor a fast one wait
	hud._clock_ms = func() -> int: return now[0]
	hud.flash_notice("Layout write denied (HTTP 401)", 6.0)
	now[0] += 5999
	assert_true(hud._notice_active(), "notice active until its time is up")
	await get_tree().process_frame
	assert_true(bar.text.begins_with("⚠ Layout write denied"), "hint bar shows the notice")
	now[0] += 1
	assert_false(hud._notice_active(), "notice expires")
	await get_tree().process_frame
	assert_false(bar.text.begins_with("⚠"), "hint bar returns to hover hints")
	hud.queue_free()
	await get_tree().process_frame


# A long text gets smaller letters rather than losing its end.
func test_a_notice_is_shown_whole() -> void:
	var hud: Node3D = await _make_hud()
	var bar: Label = hud.get_node("HudViewport/HudControl/Root/Actions/HintBar")
	hud.flash_notice("Your role does not allow this. Ask an administrator of the server for the editor role.", 60.0)
	await get_tree().process_frame
	await get_tree().process_frame
	var tall: float = bar.get_theme_font("font").get_multiline_string_size(bar.text, HORIZONTAL_ALIGNMENT_LEFT, bar.size.x, bar.get_theme_font_size("font_size")).y
	assert_lte(tall, bar.size.y + 1.0)
	hud.queue_free()
	await get_tree().process_frame


func test_memory_buttons_and_the_route_line() -> void:
	var hud: Node3D = await _make_hud()
	var b: Button = hud.show_pages.memory
	assert_true(_page(hud, "view").is_ancestor_of(b))
	assert_eq(b.action_mode, BaseButton.ACTION_MODE_BUTTON_PRESS, "press-fire (Invariant 4)")
	watch_signals(hud)
	b.pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["memory_cloud_toggle"])
	hud.set_memory_cloud_state(true, "Memory: 6000", "Age")
	assert_eq(b.state_text(), "☑ 6000")
	assert_eq(hud.show_pages.memory_colour.state_text(), "Age")
	var line: Label = hud.show_pages.route
	assert_false(line.visible, "hidden without a route")
	hud.set_memory_route_line("Route: 50 of 50 sidecar hits are in the sample · 50 of 50 sampled agree with the local top-k")
	assert_true(line.visible)
	assert_eq(line.get_line_count(), 1, "a single line")
	hud.set_memory_route_line("")
	assert_false(line.visible)
	assert_eq((hud.get_node("HudPanel").material_override as Material).render_priority, 20, "HUD panel above the route")
	hud.queue_free()
	await get_tree().process_frame


# --- ADR-2143 A6: what the server of the box in focus cannot do ----------------

func test_codescape_greys_what_its_server_cannot_do_and_says_so_in_place() -> void:
	var hud: Node3D = await _make_hud()
	hud.set_backend_capabilities(BackendCaps.for_mode("codescape"))
	await get_tree().process_frame
	for b: Button in hud.get_node(TABBAR).get_children():
		assert_true(b.visible, "every place stays where it was")
	var greyed := 0
	var live := 0
	for b: Button in _all_buttons(hud.get_node(TABS)):
		if not b.has_meta("cap"):
			live += 1
			continue
		if b.disabled:
			greyed += 1
			assert_eq(str(b.get_meta("hint")), BackendCaps.UNSUPPORTED_HINT, "%s explains itself" % b.text)
			if b.has_method("state_text"):
				assert_eq(b.state_text(), "— " + BackendCaps.UNSUPPORTED_SHORT)
	assert_gt(greyed, 10, "physics, fold, cycles, layout, rings, memory and demonstration")
	assert_gt(live, 5, "edges, node size, colours, hulls and beat stay live")
	hud.set_backend_capabilities(BackendCaps.for_mode("visionclaw"))
	for b: Button in _all_buttons(hud.get_node(TABS)):
		if b.has_meta("cap"):
			assert_eq(str(b.get_meta("hint")), str(b.get_meta("hint_base")), "hint restored")
	assert_false(hud.layout_pages.reset.disabled)
	hud.queue_free()
	await get_tree().process_frame


func _all_buttons(root: Node) -> Array:
	return root.find_children("*", "Button", true, false)


# Every box has its own row, so nothing has to be cycled through first.
func test_the_boxes_page_and_the_selection_line() -> void:
	var hud: Node3D = await _make_hud()
	watch_signals(hud)
	var row: Control = _page(hud, "boxes").get_node("Box_ontology")
	for pair: Array in [["To front", "volume_front:ontology"], ["Enter", "volume_enter:ontology"], ["Focus", "volume_focus:ontology"], ["Ontology", "volume_toggle:ontology"]]:
		_find_button(row, pair[0]).pressed.emit()
		assert_signal_emitted_with_parameters(hud, "control_pressed", [pair[1]])
	hud.set_volume_state(&"ontology", {&"ontology": {"shown": false, "online": false, "entered": true, "name": "Ontology"}})
	assert_eq(_find_button(row, "Ontology").state_text(), "☐ Hidden")
	assert_eq(_find_button(row, "Focus").state_text(), "☑ Yes")
	_find_button(row, "Leave").pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["volume_leave"])
	hud.set_volume_state(&"ontology", {&"ontology": {"shown": true, "online": false, "name": "Ontology"}})
	assert_eq(_find_button(row, "Ontology").state_text(), "☑ No server")
	hud.set_selection_info("Ontology", "Agent")
	assert_eq(hud._resting_hint(), "Selected in Ontology: Agent")
	hud.set_selection_info("", "")
	assert_eq(hud.selection_line(), "")
	hud.queue_free()
	await get_tree().process_frame


# --- Room ----------------------------------------------------------------------

func test_rooms_are_joined_by_name_and_an_id_is_the_way_in_for_those_who_have_one() -> void:
	var hud: Node3D = await _make_hud()
	watch_signals(hud)
	var rooms: RefCounted = hud.room_pages
	hud.set_room(rooms.PREFIX + "0123456789ab")
	hud._on_connection_status(true)
	assert_eq((rooms.room_list.get_child(1) as Button).state_text(), "No answer yet")
	hud.set_people([])
	var names: Array = rooms.room_list.get_children().map(func(b: Button) -> Array: return [b.text, b.state_text()])
	assert_eq(names, [["Main room", "Join →"], ["Room 6789ab", "You are here"]])
	(rooms.room_list.get_child(0) as Button).pressed.emit()
	assert_signal_emitted_with_parameters(hud, "join_requested", [rooms.MAIN_ROOM])
	rooms.open_keyboard()
	rooms.keyboard.submitted.emit("12g")
	assert_true(rooms.keyboard.visible, "a wrong id is not sent")
	assert_string_contains(rooms.id_status.text, "12 characters")
	rooms.keyboard.submitted.emit("ABCDEF012345")
	assert_signal_emitted_with_parameters(hud, "join_requested", [rooms.PREFIX + "abcdef012345"])
	assert_false(rooms.keyboard.visible)
	hud.set_people(["Ada, at a desk"])
	assert_string_contains(hud._room_line.text, "1 other")
	assert_string_contains(hud.people_line(), "Ada, at a desk")
	hud._on_connection_status(false)
	for said: String in [hud._room_line.text, hud.people_line()]:
		assert_false("other" in said or "Ada" in said, "nobody is named without a connection: " + said)
	hud._on_connection_status(true)
	hud.set_room(rooms.MAIN_ROOM)
	assert_false("Ada" in hud.people_line(), "she was in the other room")
	assert_string_contains(hud._room_line.text, "not known")
	hud.queue_free()
	await get_tree().process_frame


func test_the_main_room_and_ones_own_stay_whatever_else_is_visited() -> void:
	var hud: Node3D = await _make_hud()
	var rooms: RefCounted = hud.room_pages
	var id := func(i: int) -> String: return rooms.PREFIX + "%012d" % i
	for i: int in range(1, 21):
		hud.set_room(id.call(i))
	assert_eq(rooms._rooms.size(), rooms.MOST_ROOMS)
	assert_eq(rooms._rooms.slice(0, 4), [rooms.MAIN_ROOM, id.call(1), id.call(20), id.call(19)] as Array[String], "then the last visited")
	hud.set_room(id.call(15))
	assert_eq(rooms._rooms[2], id.call(15))
	assert_eq(rooms.room_list.get_child_count(), rooms.MOST_ROOMS, "the list scrolls")
	hud.queue_free()
	await get_tree().process_frame


func test_the_demonstration_asks_twice_unless_surely_alone() -> void:
	var hud: Node3D = await _make_hud()
	var said: Array = []
	hud.control_pressed.connect(func(a: String) -> void: said.append(a))
	var demo: Button = hud.agents_pages.demo
	hud.set_room(hud.room_pages.MAIN_ROOM)
	hud._on_connection_status(true)
	demo.pressed.emit()
	assert_eq(said, [], "the room has not said who is in it")
	assert_string_contains(demo.text, "others may be here")
	assert_string_contains(hud._room_line.text, "not known")
	assert_string_contains(hud.people_line(), "does not answer")
	hud.set_people([])
	hud._shared_press.forget()
	assert_string_contains(hud._room_line.text, "nobody else")
	demo.pressed.emit()
	assert_eq(said, ["toggle_demo"])
	hud.set_people(["Ada, at a desk"])
	demo.pressed.emit()
	assert_eq(said.size(), 1)
	assert_string_contains(demo.text, "again")
	HeldPress.of(hud._shared_press).seen(1000)
	demo.pressed.emit()
	assert_eq(said, ["toggle_demo", "toggle_demo"])
	assert_eq(demo.text, "Demonstration")
	hud.queue_free()
	await get_tree().process_frame


func test_every_hint_can_be_read_whole() -> void:
	var hud: Node3D = await _make_hud()
	await get_tree().process_frame
	var hints: Array[String] = [hud.MIC_BEAT_HINT, hud.MIC_VOICE_HINT, hud.MIC_SENDING_HINT, hud.MIC_MUTED_HINT, hud.MIC_IDLE_HINT]
	for c: Node in hud._root.find_children("*", "Control", true, false):
		if c.has_meta("hint"):
			hints.append(str(c.get_meta("hint")))
	assert_gt(hints.size(), 100)
	for h: String in hints:
		assert_true(hud._fits(h, hud.HINT_FONTS[-1]), "%d: %s" % [h.length(), h])
	hud.queue_free()
	await get_tree().process_frame


func test_a_long_notice_is_whole_and_clear_of_the_actions() -> void:
	var hud: Node3D = await _make_hud()
	await get_tree().process_frame
	var said: String = hud.decisions.pairing_code_notice(200, '{"device_code": "ABCD2345", "expires_in_secs": 300}').replace("key ,", "key %s," % "a1".repeat(32))
	hud.flash_notice(said, 30.0)
	hud._process(0.0)
	await get_tree().process_frame
	assert_true(hud._long.visible)
	assert_eq(hud._long_text.text, "⚠ " + said)
	assert_eq(hud._long_text.get_line_count(), hud._long_text.get_visible_line_count())
	var box: Rect2 = hud._long.get_global_rect()
	assert_lte(box.end.y, hud._mute.get_global_rect().position.y)
	assert_gte(box.position.x, 0.0)
	# The two about hulls the frame budget has no room for.
	const Parity := preload("res://scripts/graph_parity.gd")
	for hulls: String in [Parity.NO_ROOM, Parity.SOME_ROOM % [31, 32]]:
		hud.flash_notice(hulls, 30.0)
		hud._process(0.0)
		await get_tree().process_frame
		var where: Label = hud._long_text if hud._long.visible else hud._hint
		assert_eq(where.text, "⚠ " + hulls)
		assert_eq(where.get_line_count(), where.get_visible_line_count(), hulls)
	hud.flash_notice("Short", 4.0)
	hud._process(0.0)
	assert_false(hud._long.visible)
	hud.queue_free()
	await get_tree().process_frame


func test_the_main_room_is_the_one_the_client_opens() -> void:
	assert_eq(preload("res://scripts/hud_room_pages.gd").MAIN_ROOM, preload("res://scripts/graph_scene.gd").DEFAULT_ROOM_URN)


func test_a_lost_connection_says_what_to_do() -> void:
	var hud: Node3D = await _make_hud()
	watch_signals(hud)
	hud._on_connection_status(false)
	assert_eq(hud._conn.text, "⚠ Not connected")
	assert_true(hud._remedy.is_visible_in_tree())
	await get_tree().process_frame
	assert_gte(hud._remedy.size.y, 64.0, "as easy to hit as the tabs")
	assert_gte(hud._remedy.get_global_rect().position.y, 8.0, "and inside the panel's edge")
	assert_lte(hud._remedy.get_global_rect().end.y, (hud._tab_buttons["find"] as Button).get_global_rect().position.y)
	hud._remedy.pressed.emit()
	assert_signal_emitted(hud, "reconnect_pressed")
	hud._on_connection_status(true)
	assert_false(hud._remedy.is_visible_in_tree())
	hud.queue_free()
	await get_tree().process_frame


# --- Find ----------------------------------------------------------------------

func test_find_types_a_name_and_goes_to_what_is_pressed() -> void:
	var hud: Node3D = await _make_hud()
	watch_signals(hud)
	hud.show_page("find")
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["find_top"])
	hud.find_pages.open_name_keyboard()
	hud.find_pages.name_keyboard.submitted.emit("gate")
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["find_name:gate"])
	assert_false(hud.find_pages.name_keyboard.visible)
	hud.set_found_names("Found", [{"id": 7, "label": "Violet Gate"}])
	(hud.find_pages.name_list.get_child(0) as Button).pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["find_go:7"])
	hud.queue_free()
	await get_tree().process_frame


# ---- the hierarchy's distances say which switch makes them act -----------------------------

func test_a_distance_without_its_shape_is_shown_idle() -> void:
	var hud: Node3D = await _make_hud()
	var p: RefCounted = hud.layout_pages
	var name_l: Label = p.shells.get_child(0)
	var show := func(act: bool, by_mode: bool) -> void:
		hud.set_control_states(act and not by_mode, false, false, by_mode)
		p.set_values(120.0, 60.0, 0.0, "", act)
	show.call(false, false)
	assert_eq(name_l.text, "Spheres: distance between spheres\nIdle while Spheres is off")
	assert_lt(p.shells.modulate.a, 1.0)
	assert_false(p.shells_value.text.is_empty(), "the stored number stays in view")
	show.call(true, false)
	assert_eq(name_l.text, "Spheres: distance between spheres")
	assert_eq(p.shells.modulate.a, 1.0)
	show.call(true, true)
	assert_string_contains(p.hierarchy.get_node("State").text, "by the layout mode")
	hud.render_forces("Levels", 0, 8, false, [{"label": "Levels: pull", "value": "0.030", "idle": "Levels"}])
	assert_eq((p.force_rows[0]["name"] as Label).text, "Levels: pull  (idle)")
	hud.render_forces("Levels", 0, 8, true, [{"label": "Levels: pull", "value": "0.030", "idle": ""}])
	assert_eq((p.force_rows[0]["name"] as Label).text, "Levels: pull")
	hud.queue_free()
	await get_tree().process_frame
