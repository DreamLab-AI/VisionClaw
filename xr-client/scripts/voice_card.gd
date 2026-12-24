extends Node3D

## What hold to talk shows (ADR-2262): a small card low in the view, there only while
## there is something to read. The panel may be behind the wearer; this never is.

const WIDTH_M := 0.62
const FONT := 34
const PIXEL := 0.00075
const MARGIN_M := 0.02
## The middle of its upper edge: under a menu in the middle of the view. It grows downwards.
const TOP := Vector3(0.0, -0.2, -1.0)
const RED := Color(1.0, 0.42, 0.38)
const BLUE := Color(0.55, 0.80, 1.0)
const AMBER := Color(1.0, 0.78, 0.40)

var _title: Label3D = null
var _body: Label3D = null
var _back: MeshInstance3D = null
var _left: float = 0.0


func _init() -> void:
	name = "VoiceCard"
	position = TOP
	visible = false
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	mat.albedo_color = Color(0.03, 0.05, 0.09, 0.88)
	mat.no_depth_test = true
	mat.render_priority = 22
	_back = MeshInstance3D.new()
	_back.mesh = QuadMesh.new()
	_back.material_override = mat
	_back.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(_back)
	_title = _line(FONT + 4)
	_body = _line(FONT)


func _line(size: int) -> Label3D:
	var l := Label3D.new()
	l.pixel_size = PIXEL
	l.font_size = size
	l.outline_size = 0     # the card is dark behind the letters, and an outline is a draw call
	l.width = WIDTH_M / PIXEL
	l.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	l.horizontal_alignment = HORIZONTAL_ALIGNMENT_LEFT
	l.vertical_alignment = VERTICAL_ALIGNMENT_TOP
	l.no_depth_test = true
	l.render_priority = 24
	add_child(l)
	return l


## Shows `title` over `body` for `seconds`, or until something else is shown (0).
func show_text(title: String, body: String, colour: Color, seconds: float) -> void:
	_title.text = title
	_title.modulate = colour
	_body.text = body
	_body.visible = body != ""
	var th: float = _height(_title)
	var bh: float = _height(_body) if _body.visible else 0.0
	var gap: float = 0.008 if _body.visible else 0.0
	var h: float = th + gap + bh
	# Left-aligned text begins at the label's origin.
	_title.position = Vector3(-WIDTH_M / 2.0, 0.0, 0.001)
	_body.position = Vector3(-WIDTH_M / 2.0, -th - gap, 0.001)
	(_back.mesh as QuadMesh).size = Vector2(WIDTH_M, h) + Vector2.ONE * 2.0 * MARGIN_M
	_back.position = Vector3(0.0, -h / 2.0, 0.0)
	_left = seconds
	visible = true


# Label3D measures itself only when it is next drawn, so the font is asked, to break the
# lines as the label does: a name with nowhere to break is broken all the same.
func _height(l: Label3D) -> float:
	var font: Font = l.font if l.font != null else ThemeDB.fallback_font
	var breaks: int = TextServer.BREAK_MANDATORY | TextServer.BREAK_WORD_BOUND | TextServer.BREAK_ADAPTIVE
	return font.get_multiline_string_size(l.text, l.horizontal_alignment, l.width, l.font_size, -1, breaks).y * PIXEL


func text() -> String:
	return "%s\n%s" % [_title.text, _body.text] if visible else ""


func put_away() -> void:
	visible = false


func step(delta: float) -> void:
	if visible and _left > 0.0:
		_left -= delta
		if _left <= 0.0:
			visible = false
