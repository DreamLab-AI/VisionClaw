extends RefCounted
## Shared, motion-free instrument palette for world-space XR controls.
## Contrast comes from opaque surfaces and focus outlines, independent of bloom.
const INK := Color("0b1424")
const SURFACE := Color("13243a")
const RAISED := Color("1d3550")
const LINE := Color("375774")
const TEXT := Color("edf5ff")
const MUTED := Color("adbed2")
const CYAN := Color("79dfef")
## Open Sans SemiBold plus every symbol the HUD shows (fonts/build_hud_font.py).
## Godot's default font lacks the arrows, shapes and check boxes, and each
## missing glyph came from a fallback font with its own texture, breaking the
## canvas batch at every symbol.
const FONT_PATH := "res://fonts/HudSans-SemiBold.ttf"

## ADR-2033: the one place a ray-driven button's press mode is set. Pulling the
## trigger jolts the ray, so a click that waits for the release is often lost.
## Returns the button so it can wrap a constructor.
static func press_fire(b: BaseButton) -> BaseButton:
	b.action_mode = BaseButton.ACTION_MODE_BUTTON_PRESS
	return b


static func box(fill: Color, border: Color, radius: int = 10, width: int = 1) -> StyleBoxFlat:
	var s := StyleBoxFlat.new()
	s.bg_color = fill
	s.border_color = border
	s.set_border_width_all(width)
	s.set_corner_radius_all(radius)
	s.content_margin_left = 14
	s.content_margin_right = 14
	s.content_margin_top = 6
	s.content_margin_bottom = 6
	return s

static func create() -> Theme:
	var t := Theme.new()
	t.default_font = load(FONT_PATH) as Font
	t.default_font_size = 28
	for kind in ["Label", "Button", "CheckButton", "LineEdit", "RichTextLabel"]:
		t.set_color("font_color", kind, TEXT)
		t.set_color("font_hover_color", kind, TEXT)
		t.set_color("font_focus_color", kind, TEXT)
		t.set_color("font_pressed_color", kind, TEXT)
		t.set_color("font_disabled_color", kind, MUTED)
	for kind in ["Button", "CheckButton"]:
		t.set_stylebox("normal", kind, box(SURFACE, LINE))
		t.set_stylebox("hover", kind, box(RAISED, CYAN, 10, 2))
		t.set_stylebox("pressed", kind, box(Color("24495d"), CYAN, 10, 2))
		t.set_stylebox("disabled", kind, box(INK, Color("27374b")))
		var focus := box(Color.TRANSPARENT, CYAN, 10, 3)
		focus.draw_center = false
		t.set_stylebox("focus", kind, focus)
	t.set_stylebox("panel", "Panel", box(INK, LINE, 14))
	t.set_stylebox("panel", "PanelContainer", box(INK, LINE, 14))
	t.set_stylebox("normal", "LineEdit", box(INK, LINE))
	t.set_stylebox("focus", "LineEdit", box(INK, CYAN, 10, 2))
	t.set_color("caret_color", "LineEdit", CYAN)
	t.set_color("font_placeholder_color", "LineEdit", MUTED)
	t.set_color("selection_color", "LineEdit", Color("305b73"))
	t.set_color("default_color", "RichTextLabel", TEXT)
	# [b] uses the same face (headings carry the accent colour instead): a
	# separate bold face is a second glyph texture and splits the text batch.
	t.set_font("normal_font", "RichTextLabel", t.default_font)
	t.set_font("bold_font", "RichTextLabel", t.default_font)
	# HSlider (the radial menu's overflow ring): a 14 px track with the filled
	# part in cyan, and a 36 px grabber, so the value reads at arm's length.
	var track := box(SURFACE, LINE, 7)
	track.content_margin_top = 7
	track.content_margin_bottom = 7
	t.set_stylebox("slider", "HSlider", track)
	t.set_stylebox("grabber_area", "HSlider", box(Color("2f6f86"), CYAN, 7))
	t.set_stylebox("grabber_area_highlight", "HSlider", box(Color("3a879f"), CYAN, 7))
	var knob := grabber_texture(36, TEXT, CYAN)
	t.set_icon("grabber", "HSlider", knob)
	t.set_icon("grabber_highlight", "HSlider", knob)
	t.set_icon("grabber_disabled", "HSlider", knob)
	var separator := StyleBoxLine.new()
	separator.color = LINE
	separator.thickness = 1
	t.set_stylebox("separator", "HSeparator", separator)
	return t

## A filled disc with a ring, `size` px across: the slider grabber. Built once
## per theme (no image file to import).
static func grabber_texture(size: int, fill: Color, ring: Color) -> ImageTexture:
	var img := Image.create(size, size, false, Image.FORMAT_RGBA8)
	var c: float = (float(size) - 1.0) * 0.5
	var r: float = float(size) * 0.5
	for y in size:
		for x in size:
			var d: float = Vector2(float(x) - c, float(y) - c).length()
			var a: float = clampf(r - d, 0.0, 1.0)   # 1 px anti-aliased edge
			var col: Color = ring if d > r - 4.0 else fill
			img.set_pixel(x, y, Color(col.r, col.g, col.b, a))
	return ImageTexture.create_from_image(img)

static func apply_tab(button: Button, selected: bool) -> void:
	button.add_theme_stylebox_override("normal", box(
		Color("24495d") if selected else INK, CYAN if selected else LINE, 10, 2 if selected else 1))
	button.add_theme_color_override("font_color", TEXT if selected else MUTED)


## Draw order of what the wearer reads and touches (render_priority): panels
## (OVERLAY_RENDER_PRIORITY, 20) and what is fixed to the view (21 to 24), then the hands and the aim
## rays over them, then the hint at an open palm.
const HAND_PRIORITY := 25
const HINT_PRIORITY := 27

const _STAMP := "shader_type spatial;
render_mode unshaded, shadows_disabled, fog_disabled, depth_draw_always%s;
void fragment() { ALPHA = 0.0; }"


## Makes `mat` a panel no node covers and no hand is hidden by. It skips the depth test, so
## nothing nearer covers it, but such a surface writes no depth either. Two invisible passes
## after it do, one where it is nearer than what was drawn and one where it is farther. What
## is drawn later, at HAND_PRIORITY and depth-tested, is then hidden only behind the panel.
static func lay_over(mat: StandardMaterial3D, priority: int) -> void:
	mat.no_depth_test = true
	mat.render_priority = priority
	var last: Material = mat
	for mode: String in ["", ", depth_test_inverted"]:
		var shader := Shader.new()
		shader.code = _STAMP % mode
		var stamp := ShaderMaterial.new()
		stamp.shader = shader
		stamp.render_priority = priority
		last.next_pass = stamp
		last = stamp
