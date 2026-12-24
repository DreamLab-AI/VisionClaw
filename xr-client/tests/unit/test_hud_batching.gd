extends "res://addons/gut/test.gd"

# HUD canvas batching (scripts/hud_batching.gd). Measured on HP before the fix:
# a HUD re-render cost 59-73 draw calls and up to 8 242 primitives, because
# every StyleBoxFlat (rounded, anti-aliased) is a polygon the Compatibility
# renderer draws on its own and that splits the text batch around it. Boxes
# are now nine-patches from one shared atlas, drawn by a background layer
# (z -1) under all text, so backgrounds batch together and text batches
# together. perf/hud_draw_calls.gd measures the result in a GL window.

const Batching := preload("res://scripts/hud_batching.gd")
const STATES := ["normal", "hover", "pressed", "disabled", "focus", "panel", "hover_pressed"]


func _hud() -> Node3D:
	var hud: Node3D = (load("res://scenes/HUD.tscn") as PackedScene).instantiate()
	add_child(hud)
	await get_tree().process_frame
	await get_tree().process_frame
	return hud


func _controls(n: Node, out: Array = []) -> Array:
	if n is Control:
		out.append(n)
	for c in n.get_children():
		_controls(c, out)
	return out


func test_no_control_draws_a_polygon_stylebox() -> void:
	var hud := await _hud()
	var bad: Array = []
	for c: Control in _controls(hud.get_node("HudViewport")):
		for st in STATES:
			if c.has_theme_stylebox(st):
				var sb := c.get_theme_stylebox(st)
				if sb is StyleBoxFlat or sb is StyleBoxLine:
					bad.append("%s:%s" % [c.get_path(), st])
	assert_eq(bad, [], "every flat/line box goes through the atlas background layer")
	hud.queue_free()


func test_layout_is_unchanged() -> void:
	Batching.enabled = false
	var plain := await _hud()
	Batching.enabled = true
	var batched := await _hud()
	await get_tree().process_frame
	assert_eq(await _moved(plain, batched), [], "content margins kept: nothing moves")
	plain.queue_free()
	batched.queue_free()


# Controls whose global rect differs between the plain and batched HUDs. The
# containers are given
# two frames to re-sort, so only batching itself can move a control.
func _moved(plain: Node3D, batched: Node3D) -> Array:
	await get_tree().process_frame
	await get_tree().process_frame
	var a: Array = _controls(plain.get_node("HudViewport"))
	var b: Array = _controls(batched.get_node("HudViewport")).filter(func(c: Control) -> bool: return not (c is Batching.HudBg))
	assert_eq(a.size(), b.size(), "same control tree apart from the background nodes")
	var moved: Array = []
	for i in mini(a.size(), b.size()):
		var ca: Control = a[i]
		var cb: Control = b[i]
		# hidden containers do not lay out their children: their sizes are stale
		if not ca.is_visible_in_tree():
			continue
		if not ca.get_global_rect().is_equal_approx(cb.get_global_rect()):
			moved.append("%s %s -> %s" % [ca.name, ca.get_global_rect(), cb.get_global_rect()])
	return moved


func test_backgrounds_follow_control_state() -> void:
	var hud := await _hud()
	var btn: Button = null
	for c in _controls(hud.get_node("HudViewport")):
		if c is Button and c.is_visible_in_tree() and not (c as Button).disabled:
			btn = c
			break
	assert_not_null(btn)
	var bg: Control = btn.get_node("HudBg")
	assert_not_null(bg, "a background node per boxed control")
	assert_eq(btn.z_index + bg.z_index, -1, "drawn in the background layer")
	assert_eq(bg.mouse_filter, Control.MOUSE_FILTER_IGNORE, "never steals the wand pointer")
	assert_eq(bg.state_name(), "normal")
	btn.disabled = true
	await get_tree().process_frame
	assert_eq(bg.state_name(), "disabled")
	btn.disabled = false
	btn.toggle_mode = true
	btn.button_pressed = true
	await get_tree().process_frame
	assert_eq(bg.state_name(), "pressed")
	hud.queue_free()


func test_atlas_covers_every_theme_box() -> void:
	var hud := await _hud()
	var od: Node = hud.get_node("HudBatching")
	assert_eq(od.unmapped(), [], "every StyleBoxFlat radius/width has an atlas region")
	assert_gt(od.converted(), 20, "the HUD's boxes were converted")
	hud.queue_free()


# The figures on Settings › About change all the time: read only there, and then every two seconds.
func test_the_running_figures_are_read_only_while_they_are_shown() -> void:
	var hud := await _hud()
	var label: Label = hud.settings_pages.stats
	await get_tree().create_timer(0.2).timeout
	assert_eq(label.text, "", "nothing is measured while another page is open")
	hud.show_page("about")
	await wait_process_frames(2)
	assert_string_contains(label.text, "frames a second")
	assert_gt(hud._stats_next_ms, Time.get_ticks_msec() + 1000)
	hud.queue_free()


func test_every_hud_glyph_is_in_the_hud_font() -> void:
	# A glyph missing from the theme font is drawn from a fallback font with
	# its own texture: one extra draw call per symbol run.
	var hud := await _hud()
	var font: Font = (hud.get_node("HudViewport/HudControl") as Control).get_theme_font("font", "Label")
	assert_eq(font.get_font_name(), "VisionClaw HUD Sans")
	var missing := {}
	var texts: Array = []
	for c in _controls(hud.get_node("HudViewport")):
		for prop in ["text"]:
			if prop in c and typeof(c.get(prop)) == TYPE_STRING:
				texts.append(c.get(prop))
		if c is RichTextLabel:
			texts.append((c as RichTextLabel).get_parsed_text())
	# strings hud.gd writes at runtime (hint bar, notices, toggles)
	texts.append_array(["⚠ ", "☑", "☐", "▲", "▼", "●", "×", "←", "→", "—", "…", "“”", "›"])
	# memory search captions and the keyboard entry line (ADR-2136)
	texts.append_array(["route: query point → sidecar top-k (5 drawn, 4 in sample; not a search path)", "hud layout|", "☐"])
	for t: String in texts:
		for i in t.length():
			var cp := t.unicode_at(i)
			if cp >= 32 and cp != 0xA0 and not font.has_char(cp):
				missing[t[i]] = true
	assert_eq(missing.keys(), [], "glyphs missing from the HUD font")
	hud.queue_free()


# A PanelContainer lays the background out inside its margins; the box is still drawn round them.
func test_a_panel_with_margins_keeps_its_whole_box() -> void:
	var hud := await _hud()
	hud.show_case("c1", "Deploy?")
	await get_tree().process_frame
	await get_tree().process_frame
	var bg: Control = hud.intervention_panel.get_node("HudBg")
	assert_eq(bg.position, Vector2(24.0, 24.0))
	assert_eq(bg.box_rect(), Rect2(-bg.position, hud.intervention_panel.size))
	hud.queue_free()


# A control added and freed in the same frame (a list rebuilt twice before
# the next idle, a queue_free'd row) still had its deferred conversion walk
# queued: Godot then logged "Error calling deferred method ... _walk: Cannot
# convert argument 1 from Object to Object" in the live headset log.
func test_a_control_freed_before_its_deferred_walk_logs_no_error() -> void:
	var hud := await _hud()
	var host: Control = hud.get_node("HudViewport/HudControl")
	var b := Button.new()
	host.add_child(b)
	b.free()
	await get_tree().process_frame
	await get_tree().process_frame
	assert_engine_error_count(0, "no deferred walk on a freed node")
	hud.queue_free()


# Text of one size is one batch only if nothing of another size, and no clip region, comes between.
func test_text_of_each_size_has_a_layer_of_its_own_above_every_box() -> void:
	var hud := await _hud()
	hud.show_page("view")
	await wait_process_frames(2)
	var layer_of: Dictionary = {}
	var clipped: int = 0
	for c: Control in hud.get_node("HudViewport/HudControl/Root").find_children("*", "Control", true, false):
		if not (c is Label or c is Button):
			continue
		var z: int = 0
		var up: Node = c
		while up is CanvasItem:
			z += (up as CanvasItem).z_index
			up = up.get_parent()
		var px: int = mini(c.get_theme_font_size("font_size"), 28)
		px = px if px in [28, 24] else 22
		assert_eq(z, int(layer_of.get_or_add(px, z)), "%s at %d px" % [c.get_path(), px])
		var bg := c.get_node_or_null("HudBg") as Control
		if bg != null:
			assert_eq(z + bg.z_index, -1, "its box is under all text")
		clipped += int(c is Label and (c as Label).clip_text)
	assert_eq(layer_of.size(), 3)
	assert_eq(clipped, 1, "the help line")
	hud.queue_free()
