extends "res://addons/gut/test.gd"

const XRTheme := preload("res://scripts/xr_theme.gd")

func _hud() -> Node3D:
	var hud: Node3D = load("res://scenes/HUD.tscn").instantiate()
	add_child_autofree(hud)
	await get_tree().process_frame
	await get_tree().process_frame
	return hud

func test_nothing_in_the_header_lies_over_anything_else() -> void:
	var hud := await _hud()
	hud.set_people(["Ada, at a desk"])
	hud.set_edge_readout("Edges 20 000 of 145 692 drawn")
	hud.set_voice_live(true)
	hud._on_connection_status(false)
	await get_tree().process_frame
	var header: Control = hud.get_node("HudViewport/HudControl/Root/Header")
	assert_lte(header.get_combined_minimum_size().x, header.size.x + 1.0)
	assert_lte(header.get_global_rect().end.x, 1280.0)

func test_active_tab_uses_shape_and_surface_as_well_as_text_colour() -> void:
	var hud := await _hud()
	for tab: String in hud._tab_buttons:
		hud.show_place(tab)
		var active: Button = hud._tab_buttons[tab]
		var active_box: StyleBoxFlat = active.get_theme_stylebox("normal")
		assert_eq(active_box.border_width_bottom, 2, "selected tab has an explicit outline")
		assert_true((active.get_node("Chosen") as Control).visible, "and a bar under its word")
		for other: String in hud._tab_buttons:
			if other != tab:
				var idle: Button = hud._tab_buttons[other]
				assert_false((idle.get_node("Chosen") as Control).visible)
				assert_ne(active_box.bg_color, idle.get_theme_stylebox("normal").bg_color,
					"selection remains visible without relying on text tint")

# WCAG 2.1, 1.4.3 and Meta's accessibility page: 4.5 to 1 for text.
func test_every_text_colour_reads_on_what_it_stands_on() -> void:
	for text: Color in [XRTheme.TEXT, XRTheme.MUTED, XRTheme.CYAN, XRTheme.AMBER, preload("res://scripts/hud.gd").MIC_BADGE_COLOR]:
		assert_gte(_contrast(text, XRTheme.INK), 4.5, "%s on the panel" % text.to_html())
	var b := Button.new()
	add_child_autofree(b)
	b.theme = XRTheme.create()
	XRTheme.apply_on(b, true)
	var fill: Color = (b.get_theme_stylebox("normal") as StyleBoxFlat).bg_color
	for text: Color in [XRTheme.TEXT, XRTheme.CYAN, XRTheme.AMBER, preload("res://scripts/hud.gd").MIC_BADGE_COLOR]:
		assert_gte(_contrast(text, fill), 4.5, "%s on a control that is on" % text.to_html())

func _contrast(a: Color, b: Color) -> float:
	var la: float = a.srgb_to_linear().get_luminance()
	var lb: float = b.srgb_to_linear().get_luminance()
	return (maxf(la, lb) + 0.05) / (minf(la, lb) + 0.05)

func test_document_overlay_remains_above_the_instrument_surface() -> void:
	var hud := await _hud()
	var background: Control = hud.get_node("HudViewport/HudControl/InstrumentSurface")
	assert_eq(background.mouse_filter, Control.MOUSE_FILTER_IGNORE)
	assert_gt(hud.document_panel.z_index, background.z_index)
	assert_gt(hud.intervention_panel.z_index, background.z_index)

func test_comfort_controls_emit_intent_and_external_sync_is_silent() -> void:
	var hud := await _hud()
	watch_signals(hud)
	hud.set_visual_comfort(true, false)
	assert_signal_not_emitted(hud, "control_pressed")
	hud.settings_pages.motion.pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["visual_motion:0"])
	hud.settings_pages.low_cost.pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["visual_quality:1"])
