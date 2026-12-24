extends "res://addons/gut/test.gd"
const BackendCaps := preload("res://scripts/backend_caps.gd")

# HUD control-centre redesign (task #20): tab switching, hover-hint resolution,
# per-tab fit (no below-the-fold overflow), and preserved public API/signals.
# No godot binary in this container → these run in CI / a live session.

const TABS := "HudViewport/HudControl/Root/Tabs"
const TABBAR := "HudViewport/HudControl/Root/TabBar"
# Every HUD page (ADR-2189: pages sit under the seven section tabs, picked on the rail).
const PAGES: Array[String] = ["LayersPage", "QueryPage", "PinsPage", "EncodePage", "KeyPage", "LayoutPage",
	"ShapesPage", "ForcesPage", "LookPage", "SwarmPage", "SessionPage", "HeadsetPage", "HelpPage"]


func _make_hud() -> Node3D:
	var packed: PackedScene = load("res://scenes/HUD.tscn")
	var hud: Node3D = packed.instantiate()
	add_child(hud)
	# Two frames so the SubViewport lays out the built Control tree.
	await get_tree().process_frame
	await get_tree().process_frame
	return hud


func test_all_pages_built_and_default_graph_visible() -> void:
	var hud: Node3D = await _make_hud()
	for page_name in PAGES:
		assert_not_null(hud.get_node_or_null("%s/%s" % [TABS, page_name]), "%s exists" % page_name)
	var graph: Control = hud.get_node("%s/LayersPage" % TABS)
	assert_true(graph.visible, "Layers (section 1) is the default visible page")
	var session: Control = hud.get_node("%s/SessionPage" % TABS)
	assert_false(session.visible, "other tabs start hidden")
	hud.queue_free()
	await get_tree().process_frame


func test_show_tab_switches_exactly_one_page() -> void:
	var hud: Node3D = await _make_hud()
	hud._show_tab("session")
	assert_true((hud.get_node("%s/SessionPage" % TABS) as Control).visible, "session shown")
	assert_false((hud.get_node("%s/LayersPage" % TABS) as Control).visible, "layers hidden")
	var visible_count := 0
	for page_name in PAGES:
		if (hud.get_node("%s/%s" % [TABS, page_name]) as Control).visible:
			visible_count += 1
	assert_eq(visible_count, 1, "exactly one page visible after a tab switch")
	hud.queue_free()
	await get_tree().process_frame


func test_every_button_and_tab_has_a_hint() -> void:
	var hud: Node3D = await _make_hud()
	var missing: Array[String] = []
	# Tabs + tab bar AND the overlay panels (Document / Intervention) — every
	# interactive control anywhere in the panel must carry a hint.
	for path in [TABS, TABBAR,
			"HudViewport/HudControl/DocumentPanel",
			"HudViewport/HudControl/InterventionPanel"]:
		var root: Node = hud.get_node_or_null(path)
		if root != null:
			_collect_hintless(root, missing)
	assert_eq(missing.size(), 0, "every interactive control carries a 'hint' meta; missing: %s" % str(missing))
	hud.queue_free()
	await get_tree().process_frame


# Recurse the WHOLE subtree (recursion is outside the interactive-check, so it
# descends plain containers too), flagging any Button/CheckButton/LineEdit that
# lacks a "hint" meta.
func _collect_hintless(root: Node, out: Array) -> void:
	for n in root.get_children():
		if (n is Button or n is CheckButton or n is LineEdit) and not n.has_meta("hint"):
			out.append(String(n.name))
		_collect_hintless(n, out)


func test_hint_resolution_defaults_when_nothing_hovered() -> void:
	var hud: Node3D = await _make_hud()
	# No synthetic pointer pushed → nothing hovered → default hint.
	assert_eq(hud._resolve_hint(), "Point at a control for help", "falls back to the default hint")
	hud.queue_free()
	await get_tree().process_frame


func test_no_page_overflows_its_host() -> void:
	var hud: Node3D = await _make_hud()
	var host: Control = hud.get_node(TABS)
	assert_gt(host.size.y, 1.0, "tab host has a real height")
	for page_name in PAGES:
		var page: Control = hud.get_node("%s/%s" % [TABS, page_name])
		var need: float = page.get_combined_minimum_size().y
		assert_lte(need, host.size.y + 1.0,
			"%s min-height %.0f must fit host %.0f (no below-the-fold)" % [page_name, need, host.size.y])
	hud.queue_free()
	await get_tree().process_frame



# ADR-2170/2178: the Layout page grows by the Splat Scene group (header, Enter row and,
# for a staged scene, the Merge row) once a scene is loaded; it must still fit.
func test_the_layers_page_fits_with_the_whole_splat_group_shown() -> void:
	# ADR-2189: the splat scene is Layers › Splat scene (it was on the Layout page).
	var hud: Node3D = await _make_hud()
	var host: Control = hud.get_node(TABS)
	var page: Control = hud.get_node("%s/LayersPage" % TABS)
	for st: Dictionary in [{"enabled": true, "available": true, "stageable": true},
			{"enabled": true, "available": true, "stageable": true, "merged": true, "scale_mult": 1.41, "metres_per_unit": 3.17}]:
		hud.set_splat_state(st)
		await get_tree().process_frame
		var row: Control = page.find_child("MergeRow", true, false)
		assert_true(row != null and row.visible, "the Merge row is shown for a staged scene")
		var need: float = page.get_combined_minimum_size().y
		assert_lte(need, host.size.y + 1.0, "Layers page min-height %.0f must fit host %.0f with %s" % [need, host.size.y, st])
	hud.queue_free()
	await get_tree().process_frame

func test_public_api_and_signals_preserved() -> void:
	var hud: Node3D = await _make_hud()
	for m in ["set_controls_status", "set_control_states", "set_fold_state", "set_query_preview",
			"hide_query_preview", "show_document", "hide_document", "show_case", "clear_case",
			"set_case_count", "set_dwell_charge", "set_avatar_count", "set_mtp_ms", "flash_notice",
			"configure_intervention", "approve_selected_case", "deny_selected_case", "_on_connection_status"]:
		assert_true(hud.has_method(m), "public method preserved: %s" % m)
	for s in ["join_requested", "mute_toggled", "decision_submitted", "case_decided",
			"control_pressed", "query_execute_pressed", "query_clear_pressed"]:
		assert_true(hud.has_signal(s), "signal preserved: %s" % s)
	hud.queue_free()
	await get_tree().process_frame


func test_control_button_emits_named_action() -> void:
	var hud: Node3D = await _make_hud()
	watch_signals(hud)
	# The Reset Layout button lives on Layout › Mode (ADR-2189); press it programmatically.
	var reset := _find_button(hud.get_node("%s/LayoutPage" % TABS), "Reset Layout")
	assert_not_null(reset, "Reset Layout button exists on the Layout page")
	if reset != null:
		reset.pressed.emit()
		assert_signal_not_emitted(hud, "control_pressed", "it asks first")
		hud._shared_armed_ms -= 1000  # past the bounce of one trigger pull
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


# Wave 2, Feature 3 — type show/hide toggles live on Layers › Populations and, when
# pressed, flip their visible state and emit control_pressed
# "type_toggle:<class>:<1|0>".
func test_type_toggles_present_and_emit_on_press() -> void:
	var hud: Node3D = await _make_hud()
	var graph: Control = hud.get_node("%s/LayersPage" % TABS)
	# Starts visible → label shows "☑".
	var knowledge: Button = _find_button(graph, "Knowledge ☑")
	assert_not_null(knowledge, "Knowledge type toggle present, visible by default")
	assert_not_null(_find_button(graph, "Ontology ☑"), "Ontology toggle present")
	assert_not_null(_find_button(graph, "Agents ☑"), "Agents toggle present")
	# Pressing emits control_pressed with the now-hidden (0) state and relabels.
	watch_signals(hud)
	knowledge.pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["type_toggle:knowledge:0"])
	assert_eq(knowledge.text, "Knowledge ☐", "label flips to hidden marker")
	# Pressing again re-shows it.
	knowledge.pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["type_toggle:knowledge:1"])
	hud.queue_free()
	await get_tree().process_frame


# Colour key tab: a legend of the live palette. Every row carries a "key" meta
# (its label) + a hover hint and at least one swatch; the agent-status rows reuse
# the Swarm roster LUT so the two can never drift apart.
func test_key_tab_lists_swatch_rows() -> void:
	var hud: Node3D = await _make_hud()
	var page: Control = hud.get_node("%s/KeyPage" % TABS)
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
		assert_eq(_first_swatch(blocked).color, hud.SWARM_STATUS_COLORS[2], "blocked swatch = roster LUT")
	# Palette helpers are deterministic and opaque, like the Rust originals.
	assert_eq(hud.community_swatch(3), hud.community_swatch(3), "community swatch deterministic")
	assert_ne(hud.community_swatch(1), hud.community_swatch(2), "communities differ")
	assert_eq(hud.query_swatch(0), hud.query_swatch(8), "query palette cycles at 8")
	assert_eq(hud.query_swatch(1).a, 1.0, "query swatch opaque")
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
	var bar: Label = hud.get_node("HudViewport/HudControl/Root/HintBar")
	hud.flash_notice("Layout write denied (HTTP 401)", 60.0)  # a slow frame must not outlast it
	assert_true(hud._notice_active(), "notice active right after flash")
	await get_tree().process_frame
	assert_true(bar.text.begins_with("⚠ Layout write denied"), "hint bar shows the notice")
	hud.flash_notice("Layout write denied (HTTP 401)", 0.02)
	await get_tree().create_timer(0.1).timeout
	assert_false(hud._notice_active(), "notice expires")
	await get_tree().process_frame
	assert_true(bar.text.begins_with("ⓘ "), "hint bar returns to hover hints")
	hud.queue_free()
	await get_tree().process_frame


func test_memory_cloud_buttons_fire_on_press_and_fit_the_layers_page() -> void:
	var hud: Node3D = await _make_hud()
	var graph: Control = hud.get_node("%s/LayersPage" % TABS)
	var b: Button = hud._memory_cloud_button
	assert_not_null(b, "Memory button built")
	assert_true(graph.is_ancestor_of(b), "on the Layers page")
	assert_eq(b.action_mode, BaseButton.ACTION_MODE_BUTTON_PRESS, "press-fire (Invariant 4)")
	assert_eq(hud._memory_colour_button.action_mode, BaseButton.ACTION_MODE_BUTTON_PRESS)
	watch_signals(hud)
	b.pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["memory_cloud_toggle"])
	hud.set_memory_cloud_state(true, "Memory: 6000", "Age")
	assert_eq(b.text, "Memory: 6000")
	assert_eq(hud._memory_colour_button.text, "Cloud: Age")
	var host: Control = hud.get_node(TABS)
	assert_lte(graph.get_combined_minimum_size().y, host.size.y + 1.0, "Layers page fits its host")
	# the route's sidecar agreement: one line in the Memory row, still inside 532 px
	var line: Label = hud._memory_route_label
	assert_not_null(line)
	assert_false(line.visible, "hidden without a route")
	hud.set_memory_route_line("Route: 50 of 50 sidecar hits are in the sample · 50 of 50 sampled agree with the local top-k")
	assert_true(line.visible)
	assert_true(graph.is_ancestor_of(line), "on the Layers page, under the Memory buttons")
	assert_eq(line.get_line_count(), 1, "a single line")
	assert_lte(graph.get_combined_minimum_size().y, host.size.y + 1.0, "Layers page with the line fits its host")
	assert_lte(graph.get_combined_minimum_size().y, 532.0, "and stays within 532 px")
	hud.set_memory_route_line("")
	assert_false(line.visible)
	assert_eq((hud.get_node("HudPanel").material_override as Material).render_priority, 20, "HUD panel above the route")
	hud.queue_free()
	await get_tree().process_frame


# --- ADR-2143 A6: backend capability gating --------------------------------

func test_codescape_capabilities_grey_server_controls_and_hide_dead_tabs() -> void:
	var hud: Node3D = await _make_hud()
	hud.set_backend_capabilities(BackendCaps.for_mode("codescape"))
	await get_tree().process_frame
	var tabbar: Control = hud.get_node(TABBAR)
	var hidden: Array[String] = hud.hidden_tabs()
	assert_eq(hidden, ["forces", "swarm", "pins"] as Array[String], "dead tabs listed")
	var visible_sections := 0
	for b: Button in tabbar.get_children():
		if b.visible and b.name.begins_with("Section_"):
			visible_sections += 1
	# Forces and Pins are one page each of Layout and Explore; Swarm is all of Agents.
	assert_eq(visible_sections, 6, "the seven sections minus Agents & Governance")
	assert_false((hud.get_node("%s/Section_agents" % TABBAR) as Button).visible)
	var greyed := 0
	var live := 0
	for b: Button in _all_buttons(hud.get_node(TABS)):
		if not b.has_meta("hint_base"):
			continue
		if b.disabled:
			greyed += 1
			assert_eq(str(b.get_meta("hint")), BackendCaps.UNSUPPORTED_HINT, "greyed control explains itself")
		else:
			live += 1
	assert_gt(greyed, 10, "physics, fold, cycles, layout, radial, memory and demo controls greyed")
	assert_gt(live, 5, "edge, node size, colour, hull and beat controls stay live")
	hud.queue_free()
	await get_tree().process_frame


func test_capabilities_restore_on_switch_back_and_fall_back_to_graph() -> void:
	var hud: Node3D = await _make_hud()
	hud._show_tab("swarm")
	hud.set_backend_capabilities(BackendCaps.for_mode("codescape"))
	await get_tree().process_frame
	assert_true((hud.get_node("%s/LayersPage" % TABS) as Control).visible, "hidden active page falls back to Layers")
	hud.set_backend_capabilities(BackendCaps.for_mode("visionclaw"))
	await get_tree().process_frame
	assert_eq(hud.hidden_tabs(), [] as Array[String], "nothing hidden on VisionClaw")
	for b: Button in hud.get_node(TABBAR).get_children():
		assert_true(b.visible, "every tab back")
	for b: Button in _all_buttons(hud.get_node(TABS)):
		if b.has_meta("hint_base"):
			assert_false(b.disabled, "control re-enabled")
			assert_eq(str(b.get_meta("hint")), str(b.get_meta("hint_base")), "hint restored")
	hud.queue_free()
	await get_tree().process_frame


func _all_buttons(root: Node) -> Array:
	var out: Array = []
	for c: Node in root.get_children():
		if c is Button:
			out.append(c)
		out.append_array(_all_buttons(c))
	return out


# Spatial-volume UX, feature 5: the Session row's "Front" button sends the
# focused volume; the row still fits the panel's width.
func test_front_button_and_selection_line() -> void:
	var hud: Node3D = await _make_hud()
	watch_signals(hud)
	var session: Control = hud.get_node("%s/SessionPage" % TABS)
	var front := _find_button(session, "Front")
	assert_not_null(front, "Front button on the Session page")
	if front != null:
		hud.set_volume_state(&"ontology", {})
		front.pressed.emit()
		assert_signal_emitted_with_parameters(hud, "control_pressed", ["volume_front:ontology"])
		var row: Control = front.get_parent()
		var host: Control = hud.get_node(TABS)
		assert_lte(row.get_combined_minimum_size().x, host.size.x + 1.0, "the Session row fits the panel width")
	hud.set_selection_info("Ontology", "Agent")
	assert_eq(hud.selection_line(), "sel Ontology: Agent")
	assert_string_contains(hud._conn_status_label.text, "sel Ontology: Agent")
	hud.set_selection_info("", "")
	assert_eq(hud.selection_line(), "")
	assert_false(hud._conn_status_label.text.contains("sel "))
	hud.queue_free()
	await get_tree().process_frame
