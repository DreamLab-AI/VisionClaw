extends "res://addons/gut/test.gd"

# ADR-2189 as amended for the headset: the seven sections come from data/ia.json (generated on
# the desktop, committed byte-identical). The panel has six places of its own, two levels deep
# at most (place, then page on the rail), and every page names the sections its controls are in.

const HudIa := preload("res://scripts/hud_ia.gd")
const LabelBudget := preload("res://scripts/label_budget.gd")
const XrPrefs := preload("res://scripts/xr_prefs.gd")
const TABS := "HudViewport/HudControl/Root/Tabs"
const TABBAR := "HudViewport/HudControl/Root/TabBar"


func _make_hud() -> Node3D:
	var hud: Node3D = (load("res://scenes/HUD.tscn") as PackedScene).instantiate()
	add_child_autofree(hud)
	await get_tree().process_frame
	await get_tree().process_frame
	return hud


func _raw_ia() -> Dictionary:
	return JSON.parse_string(FileAccess.get_file_as_string(HudIa.IA_PATH))


# --- the document --------------------------------------------------------------

func test_the_committed_ia_json_parses_as_the_seven_sections() -> void:
	var doc: Dictionary = HudIa.load_doc()
	assert_true(bool(doc["ok"]), str(doc["error"]))
	var ids: Array[String] = []
	for s: Dictionary in doc["sections"]:
		ids.append(s["id"])
	assert_eq(ids, HudIa.SECTION_IDS)


func test_the_fallback_matches_the_committed_document() -> void:
	var raw: Dictionary = _raw_ia()
	for i: int in range(HudIa.FALLBACK_SECTIONS.size()):
		var f: Dictionary = HudIa.FALLBACK_SECTIONS[i]
		var r: Dictionary = raw["sections"][i]
		assert_eq(f["id"], r["id"])
		assert_eq(f["label"], r["label"])
		assert_eq(f["hotkey"], r["hotkey"])
	for k: String in HudIa.FALLBACK_SCOPES:
		assert_eq(HudIa.FALLBACK_SCOPES[k], raw["scopes"][k], "scope %s" % k)


func test_a_missing_or_malformed_document_falls_back_to_the_seven() -> void:
	var missing: Dictionary = HudIa.load_doc("res://tests/fixtures/no_such_ia.json")
	assert_false(bool(missing["ok"]))
	assert_eq((missing["sections"] as Array).size(), 7)
	var six: Dictionary = HudIa.load_doc("res://tests/fixtures/ia_six_sections.json")
	assert_false(bool(six["ok"]), "six sections are not ADR-2189's seven")
	assert_eq((six["sections"] as Array)[5]["label"], "Agents & Governance", "the built-in seven instead")


func test_the_parser_reads_labels_subsections_and_scopes() -> void:
	var doc: Dictionary = HudIa.load_doc("res://tests/fixtures/ia_min.json")
	assert_true(bool(doc["ok"]))
	assert_eq((doc["sections"] as Array)[2]["subsections"], ["Sub encode"] as Array[String])
	assert_eq(doc["scopes"]["shared"], "Fixture shared text")


# --- the places ----------------------------------------------------------------

func test_every_page_is_in_one_place_and_the_pages_cover_the_seven_sections() -> void:
	var seen: Dictionary = {}
	var covered: Dictionary = {}
	for p: Dictionary in HudIa.PLACES:
		assert_lte((p["pages"] as Array).size(), 8, "%s: no more than eight choices at once" % p["id"])
		for e: Dictionary in p["pages"]:
			assert_false(seen.has(e["page"]), "%s is in one place" % e["page"])
			seen[e["page"]] = true
			assert_gt((e["sections"] as Array).size(), 0, "%s names its section" % e["page"])
			for sid: String in e["sections"]:
				assert_has(HudIa.SECTION_IDS, sid)
				covered[sid] = true
	assert_lte(HudIa.PLACES.size(), 8)
	assert_eq(covered.size(), 7, "each of the desktop's sections has a page here")


func test_a_page_says_where_its_controls_are_on_the_desktop_in_ia_json_s_words() -> void:
	var hud := await _make_hud()
	var raw: Dictionary = _raw_ia()
	var b: Button = hud.get_node("%s/Rail/Rail_colours" % TABS)
	assert_eq(str(b.get_meta("hint")), "On the desktop: %s, %s" % [raw["sections"][0]["label"], raw["sections"][2]["label"]])


# --- the HUD -------------------------------------------------------------------

func test_the_tab_bar_is_the_six_places() -> void:
	var hud := await _make_hud()
	var texts: Array[String] = []
	for b: Button in hud.get_node(TABBAR).get_children():
		texts.append(b.text)
		assert_eq(b.action_mode, BaseButton.ACTION_MODE_BUTTON_PRESS, "Invariant 4")
	assert_eq(texts, ["Show", "Find", "Agents", "Room", "Layout", "Settings"] as Array[String])


func test_a_place_opens_its_last_page_and_the_rail_switches_within_it() -> void:
	var hud := await _make_hud()
	(hud.get_node("%s/Place_find" % TABBAR) as Button).pressed.emit()
	assert_eq(hud.active_page(), "find")
	var rail: Control = hud.get_node("%s/Rail" % TABS)
	var shown: Array = rail.get_children().filter(func(b: Button) -> bool: return b.visible).map(func(b: Button) -> String: return b.text)
	assert_eq(shown, ["By name", "Memory", "Query"])
	(rail.get_node("Rail_query") as Button).pressed.emit()
	assert_eq([hud.active_place(), hud.active_page()], ["find", "query"])
	(hud.get_node("%s/Place_room" % TABBAR) as Button).pressed.emit()
	assert_false(rail.get_children().any(func(b: Button) -> bool: return b.visible), "a place with one page shows no rail")
	(hud.get_node("%s/Place_find" % TABBAR) as Button).pressed.emit()
	assert_eq(hud.active_page(), "query", "the place remembers its page")


func test_back_fit_mute_and_legend_are_on_every_page() -> void:
	var hud := await _make_hud()
	watch_signals(hud)
	var bar: Control = hud.get_node("HudViewport/HudControl/Root/Actions")
	for id: String in HudIa.page_ids():
		hud.show_page(id)
		for n: String in ["BackButton", "FitButton", "MuteButton", "LegendButton"]:
			assert_true((bar.get_node(n) as Button).is_visible_in_tree(), "%s on %s" % [n, id])
	assert_true((bar.get_node("BackButton") as Button).disabled, "nothing to go back to yet")
	hud.set_back("going to “A”", 1)
	assert_false((bar.get_node("BackButton") as Button).disabled)
	assert_string_contains(str(bar.get_node("BackButton").get_meta("hint")), "going to “A”")
	(bar.get_node("BackButton") as Button).pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["back"])
	(bar.get_node("FitButton") as Button).pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["fit_view"])
	(bar.get_node("MuteButton") as Button).pressed.emit()
	assert_signal_emitted_with_parameters(hud, "mute_toggled", [true])
	(bar.get_node("LegendButton") as Button).pressed.emit()
	assert_eq([hud.active_place(), hud.active_page()], ["show", "legend"])


# The button names what a press does; its state says what is so, with a word, a sign and a colour
# of its own for each.
func test_the_microphone_is_on_sending_idle_or_muted_in_words_signs_and_colours() -> void:
	var hud := await _make_hud()
	var b: Button = hud.get_node("HudViewport/HudControl/Root/Actions/MuteButton")
	var seen: Dictionary = {}
	for st: Array in [[false, false, "Mute", "☐ Mic idle"], [false, true, "Mute", "● Mic on"],
			[false, false, "Mute", "▲ Sending"], [true, false, "Unmute", "× Muted"]]:
		hud.set_muted(st[0])
		hud.set_voice_live(st[1])
		hud.set_voice_sending(st[3] == "▲ Sending")
		assert_eq([b.text, b.state_text()], [st[2], st[3]])
		seen[(b.get_node("State") as Label).get_theme_color("font_color")] = true
		assert_eq(hud._mic_badge.visible, st[3] != "☐ Mic idle", "the header too, whenever it is not idle")
	assert_eq(seen.size(), 4, "four colours")
	hud.set_muted(false)
	hud.set_beat_status("Beat: 120", true)
	assert_eq([b.state_text(), hud._mic_badge.text], ["● Mic on", "● Mic on: beat"])
	hud.set_voice_sending(true)
	assert_eq([b.state_text(), hud._mic_badge.text], ["▲ Sending", "▲ Sending · ● Mic on: beat"], "what leaves the headset comes first")


func _assert_fits(hud: Node3D, id: String, called: String) -> void:
	var host: Control = hud.get_node(TABS)
	var page: Control = hud.get_node("%s/%s" % [TABS, hud.page_node_name(id)])
	var need: Vector2 = page.get_combined_minimum_size()
	assert_lte(need.y, host.size.y + 1.0, "%s height %.0f ≤ %.0f" % [called, need.y, host.size.y])
	assert_lte(need.x, host.size.x - page.offset_left + 1.0, "%s width %.0f fits beside the rail" % [called, need.x])


func test_every_page_fits_its_host_in_height_and_width_beside_the_rail() -> void:
	var hud := await _make_hud()
	assert_eq((hud.get_node(TABS) as Control).size.y, 532.0, "Invariant 5")
	# As full as they get.
	hud.set_found_names("x", range(9).map(func(i: int) -> Dictionary: return {"id": i, "label": "A name that goes on and on ".repeat(6)}))
	hud.set_people(range(12).map(func(i: int) -> String: return "Somebody %d, in a headset" % i))
	for i: int in 9:
		hud.set_room("urn:visionclaw:room:sha256-12-00000000000%d" % i)
	hud.set_splat_state({"enabled": true, "available": true, "stageable": true, "merged": true, "scale_mult": 1.41})
	hud.set_memory_route_line("Route: 50 of 50 sidecar hits are in the sample · 50 of 50 sampled agree with the local top-k")
	hud.render_forces("Repulsion", 0, 6, true, range(4).map(func(_i: int) -> Dictionary: return {"label": "Strength", "value": "120"}))
	hud.set_swarm_roster(range(20).map(func(i: int) -> Dictionary: return {"id": i, "name": "A", "status": 1}))
	for id: String in HudIa.page_ids():
		hud.show_page(id)
		await get_tree().process_frame
		_assert_fits(hud, id, id)
	hud.show_page("find")
	hud.find_pages.open_name_keyboard()
	_assert_fits(hud, "find", "the name keyboard")
	hud.show_page("memory")
	hud.find_pages.open_memory_keyboard()
	_assert_fits(hud, "memory", "the memory keyboard")
	hud.show_page("room")
	hud.room_pages.open_keyboard()
	_assert_fits(hud, "room", "the room keyboard")


func test_every_control_is_high_enough_to_touch() -> void:
	var hud := await _make_hud()
	for id: String in HudIa.page_ids():
		for b: Button in hud.get_node("%s/%s" % [TABS, hud.page_node_name(id)]).find_children("*", "Button", true, false):
			assert_gte(b.get_combined_minimum_size().y, 54.0, "%s: %s" % [id, b.text])


func test_layout_pages_carry_the_shared_scope_text_from_ia_json() -> void:
	var hud := await _make_hud()
	var shared: String = _raw_ia()["scopes"]["shared"]
	for id: String in ["arrange", "shape", "forces"]:
		var l: Label = hud.get_node("%s/%s" % [TABS, hud.page_node_name(id)]).find_child("SharedScope", true, false)
		assert_not_null(l, "%s says it is shared" % id)
		if l != null:
			assert_string_contains(l.text, shared)
	assert_null(hud.get_node("%s/ColoursPage" % TABS).find_child("SharedScope", true, false), "what stays in this headset does not")


func test_steppers_emit_and_show_their_values() -> void:
	var hud := await _make_hud()
	watch_signals(hud)
	var sizes: Control = hud.get_node("%s/SizesPage" % TABS)
	(sizes.get_node("LabelBudgetRow").get_child(3) as Button).pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["label_budget_plus"])
	(sizes.get_node("TextSizeRow").get_child(1) as Button).pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["label_text_minus"])
	hud.set_label_controls(6, 1.25)
	assert_eq((sizes.get_node("LabelBudgetRow/Value") as Label).text, "6")
	var dwell: Control = hud.get_node("%s/ComfortPage" % TABS).find_child("DwellRow", true, false)
	(dwell.get_child(3) as Button).pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["dwell_plus"])
	hud.set_headset_controls(700, false)
	assert_eq((dwell.get_node("Value") as Label).text, "0.7 s")
	assert_eq(hud.settings_pages.haptics.state_text(), "☐ Off")


# --- steps and persistence -----------------------------------------------------

func test_label_steps_stay_inside_the_pool_and_text_scales_snap() -> void:
	assert_eq(LabelBudget.step_budget(8, true), 8, "never past the pool's ranked budget")
	assert_eq(LabelBudget.step_budget(8, false), 6)
	assert_eq(LabelBudget.step_budget(0, false), 0)
	assert_eq(LabelBudget.step_text_scale(1.0, true), 1.25)
	assert_eq(LabelBudget.step_text_scale(0.75, false), 0.75)
	assert_eq(LabelBudget.snap_text_scale(1.3), 1.25)


func test_view_prefs_round_trip_in_the_test_file() -> void:
	XrPrefs.path_override = XrPrefs.of_this_run("xr_prefs.ia_test.cfg")
	DirAccess.remove_absolute(ProjectSettings.globalize_path(XrPrefs.path()))
	assert_eq(XrPrefs.get_number(XrPrefs.KEY_DWELL_MS, 600), 600.0, "default when unset")
	XrPrefs.set_number(XrPrefs.KEY_DWELL_MS, 700)
	XrPrefs.set_flag(XrPrefs.KEY_HAPTICS, false)
	assert_eq(XrPrefs.get_number(XrPrefs.KEY_DWELL_MS, 600), 700.0)
	assert_false(XrPrefs.get_flag(XrPrefs.KEY_HAPTICS, true))
	DirAccess.remove_absolute(ProjectSettings.globalize_path(XrPrefs.path()))
	XrPrefs.path_override = ""


# --- GraphScene owns the values -------------------------------------------------

func test_the_scene_steps_persists_and_applies_the_headset_controls() -> void:
	XrPrefs.path_override = XrPrefs.of_this_run("xr_prefs.ia_scene_test.cfg")
	DirAccess.remove_absolute(ProjectSettings.globalize_path(XrPrefs.path()))
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(scene)
	await get_tree().process_frame
	XrPrefs.set_number("edge_budget_hmd", 80000)
	scene._on_hud_control("edges_plus")
	assert_eq(XrPrefs.get_number("edge_budget_desktop", -1), 40000.0)
	assert_eq(XrPrefs.get_number("edge_budget_hmd", -1), 80000.0)
	assert_eq(scene._label_budget, LabelBudget.DEFAULT_BUDGET)
	scene._on_hud_control("label_budget_minus")
	assert_eq(scene._label_budget, LabelBudget.DEFAULT_BUDGET - LabelBudget.BUDGET_STEP)
	assert_eq(int(XrPrefs.get_number(XrPrefs.KEY_LABEL_BUDGET, -1)), scene._label_budget, "persisted")
	scene._on_hud_control("label_text_plus")
	assert_eq(scene._label_text_scale, 1.25)
	scene._on_hud_control("dwell_plus")
	assert_eq(scene._dwell_ms, 700)
	assert_eq(int(scene._selection.dwell_ms()), 700, "the Rust arbiter uses it")
	for _i in range(5):
		scene._on_hud_control("dwell_plus")
	assert_eq(int(scene._selection.dwell_ms()), 800, "clamped to the arbiter's band")
	scene._on_hud_control("haptics_toggle")
	assert_false(scene._haptics_on)
	assert_false(XrPrefs.get_flag(XrPrefs.KEY_HAPTICS, true))
	scene._manual_transform = true
	scene._on_hud_control("fit_view")
	assert_false(scene._manual_transform, "Fit drops the two-hand latch")
	scene.queue_free()
	await get_tree().process_frame
	# A new scene restores the stored values.
	var again: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(again)
	await get_tree().process_frame
	assert_eq(again._label_budget, LabelBudget.DEFAULT_BUDGET - LabelBudget.BUDGET_STEP)
	assert_eq(again._edge_budget, 40000)
	for source in again._sources.values():
		assert_eq(source.edge_budget, 40000)
	assert_eq(again._label_text_scale, 1.25)
	assert_eq(int(again._selection.dwell_ms()), 800)
	assert_false(again._haptics_on)
	again.queue_free()
	await get_tree().process_frame
	DirAccess.remove_absolute(ProjectSettings.globalize_path(XrPrefs.path()))
	XrPrefs.path_override = ""


func test_fit_undoes_the_two_hand_turn_and_scale_and_leaves_physics_alone() -> void:
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(scene)
	await get_tree().process_frame
	var home: Transform3D = scene._arrangement.transform
	# What _apply_two_hand_manip writes: the whole arrangement, turned and scaled.
	scene._arrangement.global_transform = Transform3D(Basis(Vector3.UP, 0.7).scaled(Vector3.ONE * 3.0), Vector3(1, 0.5, -2))
	scene._manual_transform = true
	var physics_before: float = scene._repel_k
	scene._on_hud_control("fit_view")
	assert_true(scene._arrangement.transform.is_equal_approx(home), "Fit restores the arrangement")
	assert_false(scene._manual_transform)
	assert_eq(scene._repel_k, physics_before, "no physics write")
	scene.queue_free()
	await get_tree().process_frame


func test_edges_plus_minus_change_what_each_volume_asks_for() -> void:
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(scene)
	await get_tree().process_frame
	scene._on_hud_control("edges_minus")
	assert_eq(scene._edge_budget, 10000)
	for vid: StringName in scene._sources:
		assert_eq(scene._sources[vid].edge_budget, 10000)
	scene._on_hud_control("edges_plus")
	assert_eq(scene._edge_budget, 20000)
	for _i in range(4):
		scene._on_hud_control("edges_plus")
	assert_eq(scene._edge_budget, 0)
	assert_eq(scene.hud.show_pages.edge_value.text, "All")
	scene._on_hud_control("threshold_plus")
	assert_eq(scene.hud.show_pages.threshold_value.text, "0.45")
	scene._on_hud_control("hide_filtered")
	assert_true(scene.hud.show_pages.hide_filtered.on)
	scene.queue_free()
	await get_tree().process_frame


func test_comfort_and_colour_mode_are_restored_from_the_stored_choice() -> void:
	if not OS.get_environment("XR_REDUCED_MOTION").is_empty() or not OS.get_environment("XR_VISUAL_QUALITY").is_empty():
		pending("an XR_REDUCED_MOTION / XR_VISUAL_QUALITY launch value outranks the stored choice")
		return
	XrPrefs.path_override = XrPrefs.of_this_run("xr_prefs.ia_comfort_test.cfg")
	DirAccess.remove_absolute(ProjectSettings.globalize_path(XrPrefs.path()))
	XrPrefs.set_flag(XrPrefs.KEY_REDUCED_MOTION, false)
	XrPrefs.set_flag(XrPrefs.KEY_LOW_COST, true)
	XrPrefs.set_number(XrPrefs.KEY_COLOUR_MODE, 1)
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(scene)
	await get_tree().process_frame
	await get_tree().process_frame
	var env: Node = scene.find_child("SpatialEnvironment", true, false)
	if env != null and env.has_method("get_visual_comfort"):
		var st: Dictionary = env.get_visual_comfort()
		assert_false(bool(st["reduced_motion"]), "Reduce motion off, as stored")
		assert_true(bool(st["low_cost"]), "Low-cost visuals on, as stored")
	else:
		fail_test("GraphScene has a SpatialEnvironment with get_visual_comfort")
	assert_eq(int(scene._binary_client.get_color_mode()), 1, "community colouring, as stored")
	# Pressing the toggles stores the new choice.
	scene._on_hud_control("color_mode_toggle")
	assert_eq(int(XrPrefs.get_number(XrPrefs.KEY_COLOUR_MODE, -1)), int(scene._binary_client.get_color_mode()))
	scene.queue_free()
	await get_tree().process_frame
	DirAccess.remove_absolute(ProjectSettings.globalize_path(XrPrefs.path()))
	XrPrefs.path_override = ""
