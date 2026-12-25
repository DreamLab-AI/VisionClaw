extends MultiMeshInstance3D
## Used via `const TextBatch := preload("res://scripts/text_batch.gd")`.

## Draws every Label3D of the group GROUP in one draw call.
##
## A Label3D is two draw calls, one for the outline and one for the letters, and the node
## labels, the agents' badges and the people's names together took more than half of the
## frame's fifty (perf/shipping_scene.gd). They stay Label3Ds to the code that writes them;
## this takes them off the camera's layers and draws their letters from one distance-field
## atlas, which has outline and letter in the same texture. A label with `no_depth_test` is
## drawn over everything here too, in the same call.
##
## Letters are laid out only when a text changes, and put in the buffer again when the set of
## texts or their order from far to near does. What moves every frame, the place and the
## colours, is one shader entry a label. A label this cannot draw as the Label3D would (a
## letter the font lacks, wrapped text, more than MAX_LABELS) draws itself.
##
## One call has one place in the order of see-through things. The texts come after the
## spheres' glow, the agents' beams, the cloud and the boxes, so none of those dims a text it
## stands in front of. Solid things do hide a text behind them.
##
## A text also stops growing when the wearer comes near it, or an agent at the elbow would
## fill the view with its name (`near_scale`), and an agent's task line fades out first.

const XRTheme := preload("res://scripts/xr_theme.gd")
const GROUP := &"batched_text"
const MAX_LABELS := 96                  # LABELS in batched_text.gdshader
const LAYERS_OWN := 1
## After the glow and the beams (1), before the memory route (10); and just after that while there is
## one, whose light would lie over the name of a memory pointed at.
const PRIORITY := 2
const PRIORITY_OVER_ROUTE := 11
## Raster size and range of the distance field, in atlas pixels.
const FIELD_PX := 32
const FIELD_RANGE := 10
## The atlas: LAYERS squares of LAYER_PX, a letter to each square cell of CELL_PX.
const LAYERS := 40
const LAYER_PX := 256
const CELL_PX := 64
## Letters drawn into the atlas at a time. One takes milliseconds, so a worker thread draws them,
## and a text with new ones waits a few frames until it has them all. Until then the label shows
## the text it had.
const LETTERS_AT_ONCE := 8
## Drawn when the scene loads and kept: ASCII, and the marks the scene writes itself.
const ASCII := Vector2i(32, 126)
const MARKS := "✓⚙·…→–—‘’“”"
## Drawn next, by the worker while it has nothing else to do, and forgotten when room is short:
## Latin with its accents, Greek and Cyrillic.
const SOON: Array[Vector2i] = [Vector2i(0xA1, 0x17F), Vector2i(0x384, 0x3CE), Vector2i(0x400, 0x45F), Vector2i(0x490, 0x491)]
## Frames between two looks for room for the texts that found none.
const TRY_AGAIN := 90
## A label that moves further than this in one frame has been given to another thing.
const SAME_PLACE_M := 0.2
## Label3D's outline grows the letters by a quarter of `outline_size`.
const OUTLINE_SHARE := 0.25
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
## Two labels change places in the order when one is nearer by more than this.
const SWAP_M := 0.01
## Taken off the distance of a label that is drawn over everything, so it comes last.
const OVER_ALL_M := 1.0e4
## Floats per instance: a 3 x 4 transform, a colour and the custom data.
const STRIDE := 20


## One label's text as laid out.
class Laid:
	# What it was laid out from.
	var text: String = ""
	var font_size: int = 0
	var outline_size: int = 0
	var pixel_size: float = 0.0
	var line_spacing: float = 0.0
	var offset := Vector2.ZERO
	var across: int = 0
	var down: int = 0
	var own: bool = false               # the label draws itself
	var no_room: bool = false           # there is none for its letters
	var alone: bool = false             # so the label draws itself, until they are all there
	var before: Laid = null             # what the label shows until this is ready
	var at := Vector3.ZERO              # where the label was in that frame
	var wide: float = 0.0               # its longest line, in metres
	var glyphs := PackedInt32Array()
	var pens := PackedVector3Array()    # where each stands, in font pixels, and 1 past the first line
	var ready: bool = false             # `letters` is made
	var letters := PackedFloat32Array()
	var slot: int = -1                  # the label number written in `letters`
	var seen: int = 0                   # the last frame it was on show
	var tall: float = 0.0               # the height of its letters, in metres

	func keep(label: Label3D) -> void:
		text = label.text
		font_size = label.font_size
		outline_size = label.outline_size
		pixel_size = label.pixel_size
		line_spacing = label.line_spacing
		offset = label.offset
		across = label.horizontal_alignment
		down = label.vertical_alignment
		tall = font_size * pixel_size

	func is_of(label: Label3D) -> bool:
		return text == label.text and font_size == label.font_size and outline_size == label.outline_size \
			and pixel_size == label.pixel_size and line_spacing == label.line_spacing and offset == label.offset \
			and across == label.horizontal_alignment and down == label.vertical_alignment


var _mat: ShaderMaterial = null
var _font: FontFile = null
var _rid := RID()
var _pen: FontFile = null               # the same font, to draw with: a font in use by one thread stops the other
var _atlas: Texture2DArray = null
var _sheets: Array[Image] = []
var _cells := {}                        # glyph -> [cell, its rectangle in the layer, size, offset]; [] for a blank
var _kept := {}                         # the glyphs drawn at load
var _free := PackedInt32Array()
var _frame: int = 0
var _wanted := {}                       # glyphs a text on show lacks
var _soon := PackedInt32Array()         # glyphs to draw when none is wanted, the last first
var _too_big := {}                      # glyphs no cell can hold
var _may_clear: bool = true             # unused letters may have come about since the last look
var _task: int = -1                     # the worker's, or -1
var _drawing: Array[Dictionary] = []    # what the worker makes
var _own_calls: int = 0
var _laid := {}                         # label -> Laid
var _drawn: Array[Label3D] = []
var _spare: Array[Label3D] = []         # the other of two lists that take turns
var _order := PackedInt32Array()        # slots, the farthest first
var _far := PackedFloat32Array()
var _places := PackedVector4Array()     # w is 1 for a label over everything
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
	_mat.render_priority = PRIORITY
	material_override = _mat
	_places.resize(MAX_LABELS)
	_tints.resize(MAX_LABELS)
	_edges.resize(MAX_LABELS)
	_sizes.resize(MAX_LABELS)
	_far.resize(MAX_LABELS)
	# Label3D's own font with the marks it lacks, which it takes from whatever the system has.
	var base := load(XRTheme.FONT_PATH) as FontFile
	if base == null:
		return
	_font = _field_font(base)
	_pen = _field_font(base)
	_rid = _font.get_rids()[0]
	for i: int in LAYERS:
		_sheets.append(Image.create_empty(LAYER_PX, LAYER_PX, false, Image.FORMAT_RGBA8))
	_atlas = Texture2DArray.new()
	_atlas.create_from_images(_sheets)
	_mat.set_shader_parameter("atlas", _atlas)
	var across: int = LAYER_PX / CELL_PX
	for cell: int in range(LAYERS * across * across - 1, -1, -1):
		_free.append(cell)
	var first := PackedInt32Array()
	for code: int in range(ASCII.x, ASCII.y + 1):
		first.append(_font.get_glyph_index(FIELD_PX, code, 0))
	for mark: String in MARKS:
		first.append(_font.get_glyph_index(FIELD_PX, mark.unicode_at(0), 0))
	var drawn: Array[Dictionary] = []
	_draw(_pen.get_rids()[0], first, drawn)
	_put(drawn)
	for glyph: int in first:
		_kept[glyph] = true
	for part: Vector2i in SOON:
		for code: int in range(part.x, part.y + 1):
			if _font.has_char(code):
				_soon.append(_font.get_glyph_index(FIELD_PX, code, 0))
	_soon.reverse()


static func _field_font(base: FontFile) -> FontFile:
	var font := FontFile.new()
	font.data = base.data
	font.allow_system_fallback = false
	font.multichannel_signed_distance_field = true
	font.msdf_size = FIELD_PX
	font.msdf_pixel_range = FIELD_RANGE
	return font


func _notification(what: int) -> void:
	if what == NOTIFICATION_PREDELETE and _task >= 0:
		WorkerThreadPool.wait_for_task_completion(_task)


## Whether a memory route is shown, which the texts then come after.
func set_route_shown(shown: bool) -> void:
	_mat.render_priority = PRIORITY_OVER_ROUTE if shown else PRIORITY


## What this frame's texts cost, with the labels that draw themselves.
func draw_calls() -> int:
	return (1 if multimesh.instance_count > 0 else 0) + _own_calls


## The longest line of `label` in metres at its full size, 0 before it was first on show.
func width_of(label: Label3D) -> float:
	var laid: Laid = _laid.get(label)
	return laid.wide if laid != null else 0.0


## What is left of a text's own size at `dist` metres: `tall` is the height of its letters
## (font size times pixel size) and `wide` its longest line, in metres. Never over 1.
static func near_scale(tall: float, wide: float, dist: float) -> float:
	var fits: float = minf(TALL_RAD * dist / maxf(tall, 1e-6), WIDE_RAD * dist / maxf(wide, 1e-6))
	return minf(maxf(fits, READABLE_RAD * dist / maxf(tall, 1e-6)), 1.0)


func _process(_delta: float) -> void:
	var eye: Camera3D = get_viewport().get_camera_3d()
	if _font == null or eye == null:
		return
	var from: Vector3 = eye.global_position
	_frame += 1
	_take_letters()
	_may_clear = _may_clear or _frame % TRY_AGAIN == 0
	_wanted.clear()
	_own_calls = 0
	var shown: Array[Label3D] = _spare
	shown.clear()
	var stale: bool = false
	for label: Label3D in get_tree().get_nodes_in_group(GROUP):
		if not label.is_visible_in_tree() or label.text == "":
			continue
		var laid: Laid = _laid.get(label)
		if laid == null or not laid.is_of(label):
			var had: Laid = laid
			laid = _shape(label)
			laid.keep(label)
			# A label that was hidden or has jumped now names something else.
			if had != null and not laid.own and had.seen == _frame - 1 \
					and had.at.distance_to(label.global_position) < SAME_PLACE_M:
				laid.before = had if had.ready else had.before
			_laid[label] = laid
			stale = true
			_may_clear = true
		laid.seen = _frame
		laid.at = label.global_position
		if not laid.own and not laid.ready and _has_letters(laid):
			_build(laid, label)
			laid.before = null
			stale = true
		var mine: bool = not laid.own and not laid.alone and shown.size() < MAX_LABELS
		var layers: int = 0 if mine else LAYERS_OWN
		if label.layers != layers:
			label.layers = layers
		if not mine:
			label.scale = Vector3.ONE * near_scale(laid.tall, laid.wide, from.distance_to(label.global_position))
			_own_calls += 2 if label.outline_size > 0 and label.outline_modulate.a > 0.0 else 1
		elif laid.ready or laid.before != null:
			shown.append(label)
	_send_for_letters()
	var moved: bool = false
	for i: int in shown.size():
		var label: Label3D = shown[i]
		var at: Vector3 = label.global_position
		var dist: float = from.distance_to(at)
		var over: bool = label.no_depth_test
		_far[i] = dist - (OVER_ALL_M if over else 0.0)
		var place := Vector4(at.x, at.y, at.z, 1.0 if over else 0.0)
		var tint: Color = label.modulate
		var edge: Color = label.outline_modulate
		var second: float = 1.0
		if label.get_meta(SECOND_FADES, false):
			second = smoothstep(SECOND_GONE_M, SECOND_FULL_M, dist)
		var laid: Laid = _on_show(label)
		var size := Vector2(near_scale(laid.tall, laid.wide, dist), second)
		if _places[i] != place or _tints[i] != tint or _edges[i] != edge or _sizes[i] != size:
			_places[i] = place
			_tints[i] = tint
			_edges[i] = edge
			_sizes[i] = size
			moved = true
	if stale or shown != _drawn:
		_spare = _drawn
		_drawn = shown
		_rebuild()
	elif not _in_order():
		_rebuild()
	if moved:
		_mat.set_shader_parameter("places", _places)
		_mat.set_shader_parameter("tints", _tints)
		_mat.set_shader_parameter("edges", _edges)
		_mat.set_shader_parameter("sizes", _sizes)


# The letters `label` shows now: its text's, or those of the text it had.
func _on_show(label: Label3D) -> Laid:
	var laid: Laid = _laid[label]
	return laid if laid.ready or laid.before == null else laid.before


func _in_order() -> bool:
	for k: int in range(1, _order.size()):
		if _far[_order[k]] > _far[_order[k - 1]] + SWAP_M:
			return false
	return true


# One buffer for all the letters, the farthest label first so that a nearer one covers it.
func _rebuild() -> void:
	for label: Variant in _laid.keys():
		if not is_instance_valid(label):
			_laid.erase(label)
	var order: Array = range(_drawn.size())
	order.sort_custom(func(a: int, b: int) -> bool: return _far[a] > _far[b])
	_order = PackedInt32Array(order)
	var all := PackedFloat32Array()
	for i: int in order:
		var laid: Laid = _on_show(_drawn[i])
		if laid.slot != i:
			laid.slot = i
			for at: int in range(11, laid.letters.size(), STRIDE):
				laid.letters[at] = float(i)
		all.append_array(laid.letters)
	multimesh.instance_count = all.size() / STRIDE
	if not all.is_empty():
		multimesh.buffer = all


# Where the letters of `label` stand: as Label3D stands them, or `own` when it must draw them.
func _shape(label: Label3D) -> Laid:
	var laid := Laid.new()
	laid.own = label.font != null or label.billboard != BaseMaterial3D.BILLBOARD_ENABLED \
		or label.autowrap_mode != TextServer.AUTOWRAP_OFF
	var ts: TextServer = TextServerManager.get_primary_interface()
	var lines: Array[RID] = []
	var tall: float = -label.line_spacing
	for line: String in label.text.split("\n"):
		var shaped: RID = ts.create_shaped_text()
		ts.shaped_text_add_string(shaped, line, [_rid], label.font_size)
		lines.append(shaped)
		tall += ts.shaped_text_get_size(shaped).y + label.line_spacing
	var top: float = {VERTICAL_ALIGNMENT_TOP: 0.0, VERTICAL_ALIGNMENT_BOTTOM: tall}.get(label.vertical_alignment, tall * 0.5)
	for line: int in lines.size():
		var shaped: RID = lines[line]
		var wide: float = ts.shaped_text_get_width(shaped)
		laid.wide = maxf(laid.wide, wide * label.pixel_size)
		var x: float = {HORIZONTAL_ALIGNMENT_LEFT: 0.0, HORIZONTAL_ALIGNMENT_RIGHT: -wide}.get(label.horizontal_alignment, -wide * 0.5)
		top -= ts.shaped_text_get_ascent(shaped)
		for g: Dictionary in ts.shaped_text_get_glyphs(shaped):
			# A letter the font lacks has no font, and its code for an index.
			if g["font_rid"] != _rid:
				laid.own = true
				break
			var nudge: Vector2 = g["offset"]
			laid.glyphs.append(g["index"])
			laid.pens.append(Vector3(x + nudge.x + label.offset.x, top - nudge.y + label.offset.y, minf(line, 1.0)))
			x += float(g["advance"]) * int(g["repeat"])
		top -= ts.shaped_text_get_descent(shaped) + label.line_spacing
		ts.free_rid(shaped)
	if laid.own:
		laid.wide = _own_width(label)
	return laid


# The longest line of a label that draws itself, in metres, with whatever fonts it finds.
static func _own_width(label: Label3D) -> float:
	var font: Font = label.font if label.font != null else ThemeDB.fallback_font
	var wide: float = font.get_multiline_string_size(label.text, HORIZONTAL_ALIGNMENT_LEFT, -1, label.font_size).x
	if label.autowrap_mode != TextServer.AUTOWRAP_OFF:
		wide = minf(wide, label.width)
	return wide * label.pixel_size


# The letters of a layout as instances, outlines first.
func _build(laid: Laid, label: Label3D) -> void:
	var scale_to_font: float = float(label.font_size) / FIELD_PX
	# The outline as a share of the field's range, where the shader compares it.
	var grow: float = minf(label.outline_size * OUTLINE_SHARE / scale_to_font / FIELD_RANGE, 0.5)
	var outlines := PackedFloat32Array()
	var letters := PackedFloat32Array()
	var a_layer: int = (LAYER_PX / CELL_PX) * (LAYER_PX / CELL_PX)
	for i: int in laid.glyphs.size():
		var cell: Array = _cells[laid.glyphs[i]]
		if cell.is_empty():
			continue
		var pen: Vector3 = laid.pens[i]
		var ink: Rect2 = cell[1]
		var size: Vector2 = cell[2] * scale_to_font
		var off: Vector2 = cell[3] * scale_to_font
		var middle: Vector2 = (Vector2(pen.x + off.x, pen.y - off.y) + Vector2(size.x, -size.y) * 0.5) * label.pixel_size
		size *= label.pixel_size
		for pass_grow: float in [grow, 0.0]:
			var one := PackedFloat32Array([
				size.x, 0.0, 0.0, middle.x,
				0.0, size.y, 0.0, middle.y,
				0.0, 0.0, 1.0, 0.0,
				pass_grow, pen.z, float(int(cell[0]) / a_layer), 1.0,
				ink.position.x, ink.position.y, ink.size.x, ink.size.y])
			if pass_grow > 0.0:
				outlines.append_array(one)
			else:
				letters.append_array(one)
	outlines.append_array(letters)
	laid.letters = outlines
	laid.slot = 0
	laid.ready = true


# --- the atlas ---------------------------------------------------------------------------------

# Whether every letter of `laid` is in the atlas. Those that are not are sent for, unless there is
# no room for them all: half a text is no use, and would take the room from others.
func _has_letters(laid: Laid) -> bool:
	if _all_there(laid):
		laid.no_room = false
		laid.alone = false
		return true
	if laid.own:
		return false
	var lacks: Dictionary = _lacking(laid)
	if _wanted.size() + lacks.size() > _free.size() and _may_clear:
		laid.no_room = false
		_make_room()
		lacks = _lacking(laid)
	laid.no_room = _wanted.size() + lacks.size() > _free.size()
	if laid.no_room:
		laid.alone = true
		laid.before = null
	else:
		_wanted.merge(lacks)
	return false


func _all_there(laid: Laid) -> bool:
	for glyph: int in laid.glyphs:
		if _too_big.has(glyph):
			laid.own = true
			laid.before = null
			return false
		if not _cells.has(glyph):
			return false
	return true


func _lacking(laid: Laid) -> Dictionary:
	var lacks := {}
	for glyph: int in laid.glyphs:
		if not _cells.has(glyph) and not _wanted.has(glyph):
			lacks[glyph] = true
	return lacks


func _send_for_letters() -> void:
	if _task >= 0:
		return
	var next := PackedInt32Array(_wanted.keys().slice(0, LETTERS_AT_ONCE))
	while next.size() < LETTERS_AT_ONCE and _wanted.is_empty() and not _soon.is_empty():
		var glyph: int = _soon[-1]
		_soon.resize(_soon.size() - 1)
		if not _cells.has(glyph):
			next.append(glyph)
	if next.is_empty():
		return
	_drawing = []
	_task = WorkerThreadPool.add_task(_draw.bind(_pen.get_rids()[0], next, _drawing), false, "letters")


func _take_letters() -> void:
	if _task < 0 or not WorkerThreadPool.is_task_completed(_task):
		return
	WorkerThreadPool.wait_for_task_completion(_task)
	_task = -1
	_put(_drawing)
	_drawing = []


# Forgets the letters no text on show uses.
func _make_room() -> void:
	_may_clear = false
	_soon.clear()
	var used := _kept.duplicate()
	for laid: Laid in _laid.values():
		if laid.seen >= _frame - 1 and not laid.own:
			for one: Laid in [laid, laid.before]:
				if one != null and not one.no_room:
					for glyph: int in one.glyphs:
						used[glyph] = true
		else:
			laid.ready = false
			laid.before = null
	for glyph: int in _cells.keys():
		if not used.has(glyph):
			if not (_cells[glyph] as Array).is_empty():
				_free.append(_cells[glyph][0])
			_cells.erase(glyph)


# Makes the pictures of `glyphs`, on any thread. The text server's own sheets cannot give a
# letter's room back, so they are emptied each time and the atlas is kept here.
static func _draw(font: RID, glyphs: PackedInt32Array, out: Array[Dictionary]) -> void:
	var ts: TextServer = TextServerManager.get_primary_interface()
	var field := Vector2i(FIELD_PX, 0)
	var sheets := {}
	for glyph: int in glyphs:
		ts.font_render_glyph(font, field, glyph)
	for glyph: int in glyphs:
		var ink := Rect2i(ts.font_get_glyph_uv_rect(font, field, glyph))
		var one := {"glyph": glyph, "image": null, "size": ts.font_get_glyph_size(font, field, glyph),
			"offset": ts.font_get_glyph_offset(font, field, glyph)}
		if ink.has_area():
			var sheet: int = ts.font_get_glyph_texture_idx(font, field, glyph)
			if not sheets.has(sheet):
				sheets[sheet] = ts.font_get_texture_image(font, field, sheet)
			one["image"] = (sheets[sheet] as Image).get_region(ink)
			(one["image"] as Image).convert(Image.FORMAT_RGBA8)
		out.append(one)
	ts.font_clear_glyphs(font, field)
	ts.font_clear_textures(font, field)


# Puts drawn letters into free cells.
func _put(letters: Array[Dictionary]) -> void:
	var across: int = LAYER_PX / CELL_PX
	var touched := {}
	for one: Dictionary in letters:
		var glyph: int = one["glyph"]
		var image: Image = one["image"]
		if _cells.has(glyph):
			continue
		if image == null:
			_cells[glyph] = []
			continue
		if maxi(image.get_width(), image.get_height()) > CELL_PX - 2:
			_too_big[glyph] = true
			continue
		if _free.is_empty():
			continue                    # one prepared in vain; a text that needs it asks again
		var cell: int = _free[-1]
		_free.resize(_free.size() - 1)
		var layer: int = cell / (across * across)
		var corner := Vector2i(cell % across, (cell / across) % across) * CELL_PX
		_sheets[layer].fill_rect(Rect2i(corner, Vector2i.ONE * CELL_PX), Color(0, 0, 0, 0))
		_sheets[layer].blit_rect(image, Rect2i(Vector2i.ZERO, image.get_size()), corner + Vector2i.ONE)
		touched[layer] = true
		_cells[glyph] = [cell, Rect2(corner + Vector2i.ONE, image.get_size()), one["size"], one["offset"]]
	for layer: int in touched:
		_atlas.update_layer(_sheets[layer], layer)
