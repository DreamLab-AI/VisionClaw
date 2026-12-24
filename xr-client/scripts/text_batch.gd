extends MultiMeshInstance3D
## Used via `const TextBatch := preload("res://scripts/text_batch.gd")`.

## Draws every Label3D of the group GROUP in one draw call.
##
## A Label3D is two draw calls, one for the outline and one for the letters, and the node
## labels, the agents' badges and the people's names together took more than half of the
## frame's fifty (perf/shipping_scene.gd). They stay Label3Ds to the code that writes them;
## this takes them off the camera's layers and draws their letters from one distance-field
## atlas, which has outline and letter in the same texture.
##
## Letters are laid out only when a text or the set of texts changes. What moves every frame,
## the place and the colours, is one shader entry a label. A label this cannot draw as the
## Label3D would (a letter the font lacks, wrapped text, more than MAX_LABELS) draws itself.
##
## A text also stops growing when the wearer comes near it, or an agent at the elbow would
## fill the view with its name (`near_scale`), and an agent's task line fades out first.

const GROUP := &"batched_text"
const MAX_LABELS := 48                  # LABELS in batched_text.gdshader
const LAYERS_OWN := 1
## Raster size and range of the distance field, in atlas pixels.
const FIELD_PX := 32
const FIELD_RANGE := 10
## Sheets of letters kept, about 35 letters each.
const MAX_SHEETS := 8
## Label3D's outline grows the letters by a quarter of `outline_size`.
const OUTLINE_SHARE := 0.25
const ASCII := Vector2i(32, 126)
## The most a text may fill of the view, whichever is less: the height of a letter (2.5
## degrees) and the length of the longest line (25 degrees). A long line is never made
## smaller than the letters of READABLE_RAD (1.2 degrees) for it.
const TALL_RAD := 0.0436
const WIDE_RAD := 0.436
const READABLE_RAD := 0.021
## A label with this meta set to true loses its lines after the first between these distances
## in metres. All of it is there at arm's length.
const SECOND_FADES := &"second_line_fades"
const SECOND_FULL_M := 0.6
const SECOND_GONE_M := 0.35
## Floats per instance: a 3 x 4 transform, a colour and the custom data.
const STRIDE := 20

var _mat: ShaderMaterial = null
var _font: FontFile = null
var _rid := RID()
var _sent: int = 0                      # letters in the texture the shader has
var _laid := {}                         # label -> [what it was laid out from, its letters, metres of its longest line]
var _drawn: Array[Label3D] = []
var _places := PackedVector4Array()
var _tints := PackedColorArray()
var _edges := PackedColorArray()
var _sizes := PackedVector2Array()      # what is left of the size, and of the second line


func _init() -> void:
	name = "TextBatch"
	# After everything that moves a label this frame.
	process_priority = 1000
	cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	# The shader places the letters, so the instances' own box says nothing.
	custom_aabb = AABB(Vector3.ONE * -1000.0, Vector3.ONE * 2000.0)
	multimesh = MultiMesh.new()
	multimesh.transform_format = MultiMesh.TRANSFORM_3D
	multimesh.use_colors = true
	multimesh.use_custom_data = true
	multimesh.mesh = QuadMesh.new()
	_mat = ShaderMaterial.new()
	_mat.shader = preload("res://materials/batched_text.gdshader")
	# After the boxes, the cloud and the glass spheres, as text was sorted in front of them.
	_mat.render_priority = 1
	material_override = _mat
	_places.resize(MAX_LABELS)
	_tints.resize(MAX_LABELS)
	_edges.resize(MAX_LABELS)
	_sizes.resize(MAX_LABELS)
	var base := ThemeDB.fallback_font as FontFile
	if base == null:
		return
	_font = FontFile.new()
	_font.data = base.data
	_font.allow_system_fallback = false
	_font.multichannel_signed_distance_field = true
	_font.msdf_size = FIELD_PX
	_font.msdf_pixel_range = FIELD_RANGE
	_rid = _font.get_rids()[0]
	# Drawn now, or each letter would cost a hitch the first time it is read.
	TextServerManager.get_primary_interface().font_render_range(_rid, Vector2i(FIELD_PX, 0), ASCII.x, ASCII.y)


func draw_calls() -> int:
	return 1 if multimesh.instance_count > 0 else 0


## What is left of a text's own size at `dist` metres: `tall` is the height of its letters
## (font size times pixel size) and `wide` its longest line, in metres. Never over 1.
static func near_scale(tall: float, wide: float, dist: float) -> float:
	var fits: float = minf(TALL_RAD * dist / maxf(tall, 1e-6), WIDE_RAD * dist / maxf(wide, 1e-6))
	return minf(maxf(fits, READABLE_RAD * dist / maxf(tall, 1e-6)), 1.0)


func _process(_delta: float) -> void:
	var eye: Camera3D = get_viewport().get_camera_3d()
	if _font == null or eye == null:
		return
	var shown: Array[Label3D] = []
	var stale: bool = false
	for label: Label3D in get_tree().get_nodes_in_group(GROUP):
		if not label.is_visible_in_tree() or label.text == "":
			continue
		var key: Array = [label.text, label.font_size, label.outline_size, label.pixel_size, label.line_spacing]
		var held: Array = _laid.get(label, [])
		if held.is_empty() or held[0] != key:
			var letters: PackedFloat32Array = _lay_out(label)
			held = [key, letters, _width_of(letters)]
			_laid[label] = held
			stale = true
		var mine: bool = not (held[1] as PackedFloat32Array).is_empty() and shown.size() < MAX_LABELS
		label.layers = 0 if mine else LAYERS_OWN
		if mine:
			shown.append(label)
		else:
			label.scale = Vector3.ONE * _near_scale_of(label, eye.global_position)
	if stale or shown != _drawn:
		_rebuild(shown, eye.global_position)
	for i: int in _drawn.size():
		var label: Label3D = _drawn[i]
		var at: Vector3 = label.global_position
		_places[i] = Vector4(at.x, at.y, at.z, 0.0)
		_tints[i] = label.modulate
		_edges[i] = label.outline_modulate
		var second: float = 1.0
		if label.get_meta(SECOND_FADES, false):
			second = smoothstep(SECOND_GONE_M, SECOND_FULL_M, eye.global_position.distance_to(at))
		_sizes[i] = Vector2(_near_scale_of(label, eye.global_position), second)
	if not _drawn.is_empty():
		_mat.set_shader_parameter("places", _places)
		_mat.set_shader_parameter("tints", _tints)
		_mat.set_shader_parameter("edges", _edges)
		_mat.set_shader_parameter("sizes", _sizes)


func _near_scale_of(label: Label3D, eye: Vector3) -> float:
	return near_scale(label.font_size * label.pixel_size, _laid[label][2], eye.distance_to(label.global_position))


# The longest line of a layout in metres; 0 for a label that draws itself, which is then held
# by the height of its letters alone.
static func _width_of(letters: PackedFloat32Array) -> float:
	var from: float = 0.0
	var to: float = 0.0
	for at: int in range(0, letters.size(), STRIDE):
		from = minf(from, letters[at + 3] - letters[at] * 0.5)
		to = maxf(to, letters[at + 3] + letters[at] * 0.5)
	return to - from


# One buffer for all the letters, the farthest label first so that a nearer one covers it.
func _rebuild(shown: Array[Label3D], eye: Vector3) -> void:
	for label: Variant in _laid.keys():
		if not is_instance_valid(label):
			_laid.erase(label)
	_drawn = shown.duplicate()
	var order: Array = range(shown.size())
	order.sort_custom(func(a: int, b: int) -> bool:
		return eye.distance_squared_to(shown[a].global_position) > eye.distance_squared_to(shown[b].global_position))
	var all := PackedFloat32Array()
	for i: int in order:
		var letters: PackedFloat32Array = _laid[shown[i]][1].duplicate()
		for at: int in range(11, letters.size(), STRIDE):
			letters[at] = float(i)
		all.append_array(letters)
	multimesh.instance_count = all.size() / STRIDE
	if not all.is_empty():
		multimesh.buffer = all
		_send_atlas()


# The text server spreads the letters over sheets of one size; the shader reads one texture, so
# they are put under each other. Again only when there are letters it has not had.
func _send_atlas() -> void:
	var ts: TextServer = TextServerManager.get_primary_interface()
	var field := Vector2i(FIELD_PX, 0)
	var known: int = ts.font_get_glyph_list(_rid, field).size()
	if known == _sent:
		return
	_sent = known
	var sheets: Array[Image] = []
	for i: int in mini(ts.font_get_texture_count(_rid, field), MAX_SHEETS):
		sheets.append(ts.font_get_texture_image(_rid, field, i))
	var one: Vector2i = sheets[0].get_size()
	var all := Image.create_empty(one.x, one.y * sheets.size(), false, sheets[0].get_format())
	for i: int in sheets.size():
		all.blit_rect(sheets[i], Rect2i(Vector2i.ZERO, one), Vector2i(0, one.y * i))
	_mat.set_shader_parameter("atlas", ImageTexture.create_from_image(all))


# The letters of `label` as instances, outlines first; empty when the label must draw itself.
# Lines stand where Label3D stands them.
func _lay_out(label: Label3D) -> PackedFloat32Array:
	var none := PackedFloat32Array()
	if label.font != null or label.billboard != BaseMaterial3D.BILLBOARD_ENABLED or label.no_depth_test \
			or label.autowrap_mode != TextServer.AUTOWRAP_OFF:
		return none
	var ts: TextServer = TextServerManager.get_primary_interface()
	var lines: Array[RID] = []
	var tall: float = -label.line_spacing
	for line: String in label.text.split("\n"):
		var shaped: RID = ts.create_shaped_text()
		ts.shaped_text_add_string(shaped, line, [_rid], label.font_size)
		lines.append(shaped)
		tall += ts.shaped_text_get_size(shaped).y + label.line_spacing
	var top: float = {VERTICAL_ALIGNMENT_TOP: 0.0, VERTICAL_ALIGNMENT_BOTTOM: tall}.get(label.vertical_alignment, tall * 0.5)
	var field := Vector2i(FIELD_PX, 0)
	var scale_to_font: float = float(label.font_size) / FIELD_PX
	# The outline as a share of the field's range, where the shader compares it.
	var grow: float = minf(label.outline_size * OUTLINE_SHARE / scale_to_font / FIELD_RANGE, 0.5)
	var outlines := PackedFloat32Array()
	var letters := PackedFloat32Array()
	var ok: bool = true
	for line: int in lines.size():
		var shaped: RID = lines[line]
		var wide: float = ts.shaped_text_get_width(shaped)
		var x: float = {HORIZONTAL_ALIGNMENT_LEFT: 0.0, HORIZONTAL_ALIGNMENT_RIGHT: -wide}.get(label.horizontal_alignment, -wide * 0.5)
		top -= ts.shaped_text_get_ascent(shaped)
		for g: Dictionary in ts.shaped_text_get_glyphs(shaped):
			var index: int = g["index"]
			ts.font_render_glyph(_rid, field, index)
			var sheet: int = ts.font_get_glyph_texture_idx(_rid, field, index)
			# Glyph 0 is a letter the font does not have: Label3D finds it in another.
			ok = ok and index != 0 and sheet < MAX_SHEETS
			var size: Vector2 = ts.font_get_glyph_size(_rid, field, index) * scale_to_font
			if ok and size.x > 0.0 and size.y > 0.0:
				var off: Vector2 = ts.font_get_glyph_offset(_rid, field, index) * scale_to_font + (g["offset"] as Vector2)
				var middle: Vector2 = (Vector2(x, top) + Vector2(off.x, -off.y) + Vector2(size.x, -size.y) * 0.5 + label.offset) * label.pixel_size
				size *= label.pixel_size
				var uv: Rect2 = ts.font_get_glyph_uv_rect(_rid, field, index)
				uv.position.y += sheet * ts.font_get_glyph_texture_size(_rid, field, index).y
				for pass_grow: float in [grow, 0.0]:
					var one := PackedFloat32Array([
						size.x, 0.0, 0.0, middle.x,
						0.0, size.y, 0.0, middle.y,
						0.0, 0.0, 1.0, 0.0,
						pass_grow, minf(line, 1.0), 0.0, 1.0,
						uv.position.x, uv.position.y, uv.size.x, uv.size.y])
					if pass_grow > 0.0:
						outlines.append_array(one)
					else:
						letters.append_array(one)
			x += float(g["advance"]) * int(g["repeat"])
		top -= ts.shaped_text_get_descent(shaped) + label.line_spacing
		ts.free_rid(shaped)
	if not ok:
		return none
	outlines.append_array(letters)
	return outlines
