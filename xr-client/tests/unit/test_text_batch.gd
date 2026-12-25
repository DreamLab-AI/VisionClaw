extends GutTest
## The labels, badges and names drawn in one call (scripts/text_batch.gd), and the verdict of
## the benchmark that keeps the shipping scene inside its budget (perf/shipping_scene.gd).

const TextBatch := preload("res://scripts/text_batch.gd")
const Shipping := preload("res://perf/shipping_scene.gd")

var batch: MultiMeshInstance3D
var eye: Camera3D


func before_each() -> void:
	eye = Camera3D.new()
	add_child_autofree(eye)
	eye.current = true
	batch = TextBatch.new()
	add_child_autofree(batch)


func _label(text: String, at := Vector3(0, 0, -1)) -> Label3D:
	var l := Label3D.new()
	l.text = text
	l.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	l.add_to_group(TextBatch.GROUP)
	add_child_autofree(l)
	l.global_position = at
	return l


func _place(i: int) -> Vector4:
	return (batch._mat.get_shader_parameter("places") as PackedVector4Array)[i]


func test_two_labels_are_one_draw_call_with_an_outline_under_each_letter() -> void:
	var a := _label("Gate")
	var b := _label("Wall of 3")
	batch._process(0.0)
	assert_eq(batch.draw_calls(), 1)
	assert_eq(batch.multimesh.instance_count, 2 * (4 + 7), "an outline and a letter; a space is nothing")
	assert_eq(a.layers, 0, "the label itself is not drawn")
	assert_eq(b.layers, 0)
	assert_true(a.visible, "and is still what the rest of the scene reads")


func test_the_letters_stand_where_label3d_stands_them() -> void:
	var l := _label("Harbour\nWall")
	l.pixel_size = 0.001
	# A billboard gives the box of its whole turn, so its twin is measured.
	var twin: Label3D = l.duplicate()
	twin.remove_from_group(TextBatch.GROUP)
	twin.billboard = BaseMaterial3D.BILLBOARD_DISABLED
	add_child_autofree(twin)
	batch._process(0.0)
	await wait_process_frames(2)     # Label3D measures itself when it is next drawn
	var box := Rect2()
	var buf: PackedFloat32Array = batch.multimesh.buffer
	for i: int in batch.multimesh.instance_count:
		var at: int = i * TextBatch.STRIDE
		if buf[at + 12] > 0.0:
			continue
		var size := Vector2(buf[at], buf[at + 5])
		var one := Rect2(Vector2(buf[at + 3], buf[at + 7]) - size / 2.0, size)
		box = one if box.size == Vector2.ZERO else box.merge(one)
	var want: AABB = twin.get_aabb()
	assert_almost_eq(box.get_center().x, want.get_center().x, 0.004)
	assert_almost_eq(box.get_center().y, want.get_center().y, 0.004)
	# The field reaches its range past the ink on either side.
	assert_almost_eq(box.size.x - 2.0 * TextBatch.FIELD_RANGE * l.pixel_size, want.size.x, 0.004)


func test_a_label_that_moves_or_fades_is_followed_without_a_new_layout() -> void:
	var l := _label("Gate")
	batch._process(0.0)
	var laid: RefCounted = batch._laid[l]
	l.global_position = Vector3(1, 2, 3)
	l.modulate = Color(1, 0, 0, 0.25)
	batch._process(0.0)
	assert_eq(_place(0), Vector4(1, 2, 3, 0))
	assert_almost_eq((batch._mat.get_shader_parameter("tints") as PackedColorArray)[0].a, 0.25, 0.001)
	assert_same(batch._laid[l], laid)


func test_a_new_text_a_hidden_label_and_a_freed_one() -> void:
	var l := _label("Gate")
	var other := _label("Wall")
	batch._process(0.0)
	l.text = "Gates"
	other.visible = false
	batch._process(0.0)
	assert_eq(batch.multimesh.instance_count, 10)
	l.free()
	batch._process(0.0)
	assert_eq(batch.draw_calls(), 0)
	other.visible = true
	batch._process(0.0)
	assert_eq(batch.multimesh.instance_count, 8)
	assert_false(batch._laid.keys().any(func(k: Variant) -> bool: return not is_instance_valid(k)))


func test_a_text_the_font_cannot_write_draws_itself() -> void:
	var l := _label("港の門")
	batch._process(0.0)
	assert_eq(l.layers, TextBatch.LAYERS_OWN)
	assert_eq(batch.draw_calls(), 2, "outline and letters")
	l.outline_size = 0
	batch._process(0.0)
	assert_eq(batch.draw_calls(), 1)
	l.text = "Gate"
	batch._process(0.0)
	assert_eq(l.layers, 0)


func test_no_label_is_lost_over_the_limit() -> void:
	var all: Array = []
	for i: int in TextBatch.MAX_LABELS + 2:
		all.append(_label("N%d" % i))
	batch._process(0.0)
	assert_eq(all.filter(func(l: Label3D) -> bool: return l.layers != 0).size(), 2)


func test_the_shader_agrees_with_the_script() -> void:
	var code: String = (load("res://materials/batched_text.gdshader") as Shader).code
	assert_string_contains(code, "const int LABELS = %d;" % TextBatch.MAX_LABELS)
	assert_string_contains(code, "const float RANGE_PX = %.1f;" % TextBatch.FIELD_RANGE)


func test_labels_badges_and_names_are_batched() -> void:
	for path: String in ["res://scenes/Avatar.tscn", "res://scenes/AgentAvatar.tscn"]:
		var node: Node = add_child_autofree((load(path) as PackedScene).instantiate())
		for l: Node in node.find_children("*", "Label3D"):
			assert_true(l.is_in_group(TextBatch.GROUP), "%s %s" % [path, l.name])
	var marks: Node3D = add_child_autofree((load("res://scripts/room_marks.gd") as GDScript).new())
	assert_true(marks._name_label().is_in_group(TextBatch.GROUP), "the name over a node somebody holds")
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(scene)
	await wait_process_frames(1)
	scene._ensure_highlight_nodes()
	assert_true(scene._selection_label.is_in_group(TextBatch.GROUP), "the name of the selected node")
	scene._memory_cloud.route_changed.emit(true, 3)
	assert_eq(scene._text_batch.material_override.render_priority, TextBatch.PRIORITY_OVER_ROUTE, "a route's light lies under the texts")
	scene._memory_cloud.route_changed.emit(false, 0)
	assert_eq(scene._text_batch.material_override.render_priority, TextBatch.PRIORITY)
	for conn: Node in scene._conns.values():
		conn.close()
	scene._presence_client.close()
	scene.queue_free()
	await wait_process_frames(1)


func _view(calls: int, tris: int, complete := true, over := false) -> Dictionary:
	return {"draw_calls": calls, "triangles": tris, "complete": complete, "caps": {"over_budget": over}}


func test_the_shipping_gate_judges_the_worst_view() -> void:
	assert_true(Shipping.verdict({"a": _view(Shipping.MAX_CALLS, 100_000), "b": _view(3, 3)})["pass"])
	assert_false(Shipping.verdict({"a": _view(10, 10), "b": _view(Shipping.MAX_CALLS + 1, 10)})["pass"], "a call too many")
	assert_lt(Shipping.MAX_CALLS, 50, "some are kept free")
	assert_false(Shipping.verdict({"a": _view(10, 10), "b": _view(10, 10, true, true)})["pass"],
		"the scene itself says it is over")
	assert_false(Shipping.verdict({"a": _view(10, 100_001)})["pass"], "a triangle too many")
	assert_false(Shipping.verdict({"a": _view(10, 10, false)})["pass"], "a scene that did not fill proves nothing")
	assert_false(Shipping.verdict({})["pass"])
	# A full room has a limit for each view, and the allocator is over there.
	var limits: Dictionary = Shipping.FULL_ROOM["calls"]
	assert_eq(limits.keys(), ["overview", "panel", "knowledge", "ontology", "codescape", Shipping.ALL_AT_ONCE])
	for view: String in limits:
		var key: String = Shipping.FULL_ROOM["prefix"] + view
		assert_true(Shipping.verdict({key: _view(limits[view], Shipping.FULL_ROOM["triangles"], true, true)})["pass"], view)
		assert_false(Shipping.verdict({key: _view(limits[view] + 1, 10)})["pass"], view)
		assert_lte(limits[view], 50)
	assert_lt(limits["knowledge"], limits[Shipping.ALL_AT_ONCE], "so a saving that is lost shows")
	assert_false(Shipping.verdict({"full-panel": _view(10, int(Shipping.FULL_ROOM["triangles"]) + 1)})["pass"])


func test_only_a_named_view_may_take_spare_calls_and_never_more_than_all() -> void:
	var by_design := {"panel": {"calls": 2, "why": "a ring while a menu is open"}, "all": {"calls": 9, "why": "too much"}}
	var most: int = Shipping.MAX_CALLS
	assert_true(Shipping.verdict({"panel": _view(most + 2, 10)}, by_design)["pass"])
	assert_false(Shipping.verdict({"panel": _view(most + 3, 10)}, by_design)["pass"], "only what it was given")
	var other: Dictionary = Shipping.verdict({"panel": _view(most + 1, 10), "overview": _view(most + 1, 10)}, by_design)
	assert_false(other["pass"], "no other view")
	assert_eq(Array(other["too_many_calls"]), ["overview"])
	assert_false(Shipping.verdict({"all": _view(51, 10)}, by_design)["pass"], "50 is the end")
	for view: String in Shipping.OVER_BY_DESIGN:
		assert_ne(str(Shipping.OVER_BY_DESIGN[view].get("why", "")), "", "%s says why" % view)


# --- the angle a text may fill ----------------------------------------------------------------

func _size(i: int) -> Vector2:
	return (batch._mat.get_shader_parameter("sizes") as PackedVector2Array)[i]


# The angle of one line's letters as drawn, in degrees.
func _angle(l: Label3D, i: int) -> float:
	var em: float = l.font_size * l.pixel_size * _size(i).x
	return rad_to_deg(em / eye.global_position.distance_to(l.global_position))


func test_a_text_stops_growing_when_the_wearer_comes_near() -> void:
	var l := _label("CO  coder 1", Vector3(0, 0, -3))
	l.pixel_size = 0.0011
	batch._process(0.0)
	assert_eq(_size(0).x, 1.0, "from afar it has its own size")
	for d: float in [0.5, 0.17, 0.02]:
		l.global_position = Vector3(0, 0, -d)
		batch._process(0.0)
		assert_almost_eq(_angle(l, 0), rad_to_deg(TextBatch.TALL_RAD), 0.05, "at %.2f m" % d)


func test_a_long_text_gives_way_in_width_but_stays_readable() -> void:
	var short := _label("Gate", Vector3(0, 0, -0.3))
	var long := _label("A gate in the harbour wall", Vector3(0, 0, -0.3))
	var endless := _label("gate ".repeat(60), Vector3(0, 0, -0.3))
	for l: Label3D in [short, long, endless]:
		l.pixel_size = 0.0011
	batch._process(0.0)
	assert_lt(_size(1).x, _size(0).x)
	assert_almost_eq(batch._laid[long].wide * _size(1).x / 0.3, TextBatch.WIDE_RAD, 0.001)
	assert_almost_eq(deg_to_rad(_angle(endless, 2)), TextBatch.READABLE_RAD, 0.001, "never too small to read")


func test_everything_is_readable_at_arms_length() -> void:
	for path: String in ["res://scenes/Avatar.tscn", "res://scenes/AgentAvatar.tscn"]:
		var node: Node = (load(path) as PackedScene).instantiate()
		for l: Label3D in node.find_children("*", "Label3D"):
			var em: float = l.font_size * l.pixel_size
			var size: float = TextBatch.near_scale(em, em * 12.0, 0.65)
			assert_gte(em * size / 0.65, TextBatch.READABLE_RAD, "%s %s" % [path, l.name])
		node.free()


func test_an_agents_second_line_fades_first_and_a_persons_never() -> void:
	var l := _label("CO  coder 1\nReading the graph", Vector3(0, 0, -TextBatch.SECOND_FULL_M))
	batch._process(0.0)
	var lines := {}
	var buf: PackedFloat32Array = batch.multimesh.buffer
	for i: int in batch.multimesh.instance_count:
		lines[buf[i * TextBatch.STRIDE + 13]] = true
	assert_eq(lines.keys().size(), 2, "each letter knows its line")
	l.set_meta(TextBatch.SECOND_FADES, true)
	batch._process(0.0)
	assert_eq(_size(0).y, 1.0, "still there at arm's length")
	l.global_position.z = -(TextBatch.SECOND_FULL_M + TextBatch.SECOND_GONE_M) / 2.0
	batch._process(0.0)
	assert_almost_eq(_size(0).y, 0.5, 0.01)
	l.global_position.z = -TextBatch.SECOND_GONE_M
	batch._process(0.0)
	assert_eq(_size(0).y, 0.0)
	l.set_meta(TextBatch.SECOND_FADES, false)
	batch._process(0.0)
	assert_eq(_size(0).y, 1.0, "a line that says who somebody is stays")


func test_only_an_agents_task_line_fades() -> void:
	var agent: Node3D = add_child_autofree((load("res://scenes/AgentAvatar.tscn") as PackedScene).instantiate())
	agent.set_avatar_identity("Coder", "", false)
	assert_false(agent.badge.get_meta(TextBatch.SECOND_FADES, false), "whether the key was checked")
	agent.set_work_identity("coder 1")
	agent.set_task_caption("Reading the graph")
	assert_true(agent.badge.get_meta(TextBatch.SECOND_FADES, false))


func test_a_text_that_draws_itself_is_limited_too() -> void:
	var l := _label("港の門", Vector3(0, 0, -0.2))
	l.pixel_size = 0.0011
	batch._process(0.0)
	assert_eq(l.layers, TextBatch.LAYERS_OWN)
	assert_almost_eq(l.scale.x * 32 * 0.0011 / 0.2, TextBatch.TALL_RAD, 0.001)
	l.global_position.z = -3.0
	batch._process(0.0)
	assert_almost_eq(l.scale.x, 1.0, 0.0001)


# --- added by review -----------------------------------------------------------

func _letters(i := -1) -> Array:
	var out: Array = []
	var buf: PackedFloat32Array = batch.multimesh.buffer
	for n: int in batch.multimesh.instance_count:
		var at: int = n * TextBatch.STRIDE
		if i < 0 or int(buf[at + 11]) == i:
			out.append(buf.slice(at, at + TextBatch.STRIDE))
	return out


# FAILS on efcb9b836: Godot reports a letter the font lacks by an invalid font, not glyph 0.
func test_no_letter_is_silently_lost() -> void:
	for text: String in ["✓ ok", "⚙ go", "Gate 港"]:
		var l := _label(text)
		batch._process(0.0)
		var drawn: int = batch.multimesh.instance_count
		assert_true(l.layers != 0 or drawn == 2 * text.replace(" ", "").length(),
			"%s: batched with %d rectangles" % [text, drawn])
		l.free()


# FAILS on efcb9b836: the order is only worked out again when a text or the set changes.
func test_the_nearer_label_is_drawn_last_after_the_wearer_walks_round() -> void:
	_label("near", Vector3(0, 0, -1))
	_label("far", Vector3(0, 0, -3))
	batch._process(0.0)
	assert_eq(int(_letters()[-1][11]), 0)
	eye.global_position = Vector3(0, 0, -4)
	batch._process(0.0)
	assert_eq(int(_letters()[-1][11]), 1, "now the second label is the nearer")


func test_a_change_of_size_alone_is_laid_out_again() -> void:
	var l := _label("Gate")
	batch._process(0.0)
	var was: float = _letters()[0][0]
	l.pixel_size *= 2.0
	batch._process(0.0)
	assert_almost_eq(float(_letters()[0][0]), was * 2.0, 0.0001)


func test_each_label_keeps_its_own_outline_colour() -> void:
	var l := _label("Gate")
	l.outline_modulate = Color(1, 0, 0, 0.5)
	batch._process(0.0)
	var edge: Color = (batch._mat.get_shader_parameter("edges") as PackedColorArray)[0]
	assert_almost_eq(edge.r, 1.0, 0.01)
	assert_almost_eq(edge.g, 0.0, 0.01)
	assert_almost_eq(edge.a, 0.5, 0.01)


func test_vertical_alignment_and_line_spacing_move_the_letters() -> void:
	var l := _label("a\nb")
	l.vertical_alignment = VERTICAL_ALIGNMENT_TOP
	batch._process(0.0)
	for one: PackedFloat32Array in _letters():
		assert_lt(one[7], 0.0, "top aligned text hangs below its point")
	var apart := func() -> float:
		var ys: Array = _letters().map(func(a: PackedFloat32Array) -> float: return a[7])
		return float(ys.max()) - float(ys.min())
	var before: float = apart.call()
	l.line_spacing = 100.0
	batch._process(0.0)
	assert_almost_eq(float(apart.call()) - before, 100.0 * l.pixel_size, 0.002)


func test_a_label_let_back_under_the_limit_is_no_longer_drawn_by_itself() -> void:
	var all: Array[Label3D] = []
	for i: int in TextBatch.MAX_LABELS + 1:
		all.append(_label("N%d" % i))
	batch._process(0.0)
	var last: Array = all.filter(func(l: Label3D) -> bool: return l.layers != 0)
	assert_eq(last.size(), 1)
	all[0 if last[0] != all[0] else 1].visible = false
	batch._process(0.0)
	assert_eq((last[0] as Label3D).layers, 0)


func test_a_new_letter_reaches_the_shader() -> void:
	var l := _label("Gate")
	batch._process(0.0)
	var known: int = batch._cells.size()
	l.text = "Привет"
	batch._process(0.0)
	assert_eq(l.layers, 0)
	assert_eq(batch._cells.size(), known, "drawing one takes milliseconds, which the frame has not got")
	assert_eq(_letters().size(), 8, "so the old text stays meanwhile")
	_wait()
	assert_eq(_letters().size(), 12)
	for cell: Array in batch._cells.values().slice(known):
		var layer: Image = batch._sheets[int(cell[0]) / 16]
		assert_gt(layer.get_region(Rect2i(cell[1])).get_used_rect().size.x, 4, "it is in the atlas")
	assert_same(batch._mat.get_shader_parameter("atlas"), batch._atlas)


func test_a_text_with_new_letters_shows_the_old_one_until_it_has_them() -> void:
	var l := _label("Gate")
	batch._process(0.0)
	l.text = "Ж and Gate"
	batch._process(0.0)
	assert_eq(_letters().size(), 8, "still the old text")
	assert_eq(l.layers, 0)
	l.text = "Ж"
	batch._process(0.0)
	assert_eq(_letters().size(), 8, "also when it changes again meanwhile")
	_wait()
	assert_eq(_letters().size(), 2)
	# A label of the pool that is given to another node must not name it wrongly.
	l.text = "Њ"
	batch._cells.erase(batch._font.get_glyph_index(32, "Њ".unicode_at(0), 0))
	l.global_position.x += 1.0
	batch._process(0.0)
	assert_eq(_letters().size(), 0)
	l.text = "Gate"
	batch._process(0.0)
	l.visible = false
	batch._process(0.0)
	l.text = "Њ"
	l.visible = true
	batch._process(0.0)
	assert_eq(_letters().size(), 0)


func test_latin_greek_and_cyrillic_are_drawn_while_nothing_is_wanted() -> void:
	_wait()
	assert_true(batch._soon.is_empty())
	assert_gt(batch._free.size(), 64, "with room left for others")
	for text: String in ["Zürich", "Łódź", "Αθήνα", "Привет"]:
		var l := _label(text)
		batch._process(0.0)
		assert_eq(_letters().size(), 2 * text.length(), text)
		l.free()


func test_a_text_without_room_is_batched_once_there_is_some() -> void:
	_wait()
	var l := _label("Њ")
	var glyph: int = batch._font.get_glyph_index(32, "Њ".unicode_at(0), 0)
	batch._free.append(batch._cells[glyph][0])
	batch._cells.erase(glyph)
	var free: PackedInt32Array = batch._free
	batch._free = PackedInt32Array()
	# Every cell is in use.
	for g: int in batch._cells:
		batch._kept[g] = true
	_wait()
	assert_eq(l.layers, TextBatch.LAYERS_OWN, "no room")
	for i: int in 2 * TextBatch.TRY_AGAIN:
		batch._process(0.0)
	assert_eq(l.layers, TextBatch.LAYERS_OWN)
	assert_eq(batch._task, -1, "and nothing is drawn in vain")
	batch._free = free
	for i: int in TextBatch.TRY_AGAIN:
		batch._process(0.0)
		if batch._task < 0 and i > 1 and l.layers == 0:
			break
		if batch._task >= 0:
			assert_eq(l.layers, TextBatch.LAYERS_OWN, "it is never without a text")
			OS.delay_msec(2)
	_wait()
	assert_eq(l.layers, 0)
	assert_eq(_letters().size(), 2)


func test_closing_the_scene_waits_for_the_letters_under_way() -> void:
	var other: MultiMeshInstance3D = TextBatch.new()
	add_child(other)
	other._process(0.0)
	assert_gte(other._task, 0, "the worker is at it")
	var drawn: Array = other._drawing
	other.free()
	assert_eq(drawn.size(), TextBatch.LETTERS_AT_ONCE, "it was done before its font went")


func test_the_shipped_labels_are_batched_and_counted() -> void:
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(scene)
	await wait_process_frames(1)
	assert_not_null(scene._text_batch)
	assert_true(scene._text_batch.is_inside_tree(), "the batch is in the scene")
	for anchor: Node in scene._label_pool:
		for l: Node in anchor.find_children("*", "Label3D", false, false):
			assert_true(l.is_in_group(TextBatch.GROUP), "%s %s" % [anchor.name, l.name])
	for conn: Node in scene._conns.values():
		conn.close()
	scene._presence_client.close()
	scene.queue_free()
	await wait_process_frames(1)


func test_the_gate_takes_the_worst_view_whatever_comes_after() -> void:
	var verdict: Dictionary = Shipping.verdict({"a": _view(51, 1000), "b": _view(10, 1000)})
	assert_false(verdict.get("pass"))


func test_the_labels_offset_moves_its_letters() -> void:
	var l := _label("Gate")
	batch._process(0.0)
	var was := Vector2(_letters()[0][3], _letters()[0][7])
	l.offset = Vector2(10, 20)
	l.line_spacing = 1.0   # offset alone is not in the layout key; one line does not move for this
	batch._process(0.0)
	var now := Vector2(_letters()[0][3], _letters()[0][7])
	assert_almost_eq(now.x - was.x, 10.0 * l.pixel_size, 0.0005)
	assert_almost_eq(now.y - was.y, 20.0 * l.pixel_size, 0.0005)


func test_the_farthest_label_is_drawn_first() -> void:
	_label("near", Vector3(0, 0, -1))
	_label("far", Vector3(0, 0, -3))
	batch._process(0.0)
	assert_eq(int(_letters()[0][11]), 1)


func test_a_batched_label_that_must_now_draw_itself_is_shown_again() -> void:
	var l := _label("Gate")
	batch._process(0.0)
	assert_eq(l.layers, 0)
	l.text = "港の門"
	batch._process(0.0)
	assert_eq(l.layers, TextBatch.LAYERS_OWN)


# --- letters the font lacks, the atlas, and labels over everything ------------------------------

# Frames until every text has its letters.
func _wait() -> void:
	for i: int in 20_000:
		batch._process(0.0)
		if batch._task < 0:
			return
		OS.delay_msec(1)
	fail_test("the letters never came")


func test_the_marks_the_scene_writes_are_in_the_batch() -> void:
	for text: String in ["✓ 3f9a1c…7be2", "⚙ Reading · 3", "Knowledge → Code"]:
		var l := _label(text)
		batch._process(0.0)
		assert_eq(l.layers, 0, text)
		assert_eq(batch.multimesh.instance_count, 2 * text.replace(" ", "").length(), text)
		l.free()


func test_the_batch_writes_as_the_labels_own_font_does() -> void:
	# The HUD's font is Godot's own with symbols added; if either changes, so do all the names.
	var ts: TextServer = TextServerManager.get_primary_interface()
	for code: int in range(33, 127):
		var g: int = batch._font.get_glyph_index(32, code, 0)
		assert_almost_eq(ts.font_get_glyph_advance(batch._rid, 32, g).x,
			ThemeDB.fallback_font.get_char_size(code, 32).x, 0.6, String.chr(code))


func test_a_label_over_everything_is_in_the_same_call_and_last() -> void:
	var over := _label("Gate", Vector3(0, 0, -3))
	over.no_depth_test = true
	var near := _label("Wall", Vector3(0, 0, -1))
	batch._process(0.0)
	assert_eq(batch.draw_calls(), 1)
	assert_eq(_place(0).w, 1.0)
	assert_eq(_place(1).w, 0.0)
	assert_eq(int(_letters()[-1][11]), 0, "it is drawn after the nearer one")
	assert_eq(near.layers, 0)


func test_standing_still_makes_no_new_buffer() -> void:
	_label("near", Vector3(0, 0, -1.001))
	_label("nearly", Vector3(0, 0, -1.0))
	batch._process(0.0)
	var order: PackedInt32Array = batch._order
	eye.global_position.z = -2.0
	eye.global_position.z = -0.0
	batch._drawn[0].global_position.z = -0.999
	batch._process(0.0)
	assert_eq(batch._order, order, "a head's sway does not swap two side by side")


func test_the_atlas_makes_room_for_new_letters() -> void:
	var shown := _label("Ж")
	_wait()
	var glyph: int = batch._laid[shown].glyphs[0]
	var l := _label("a")
	# More letters than are free.
	for from: int in range(0xC0, 0x2500, 8):
		l.text = ""
		for code: int in range(from, from + 8):
			if batch._font.has_char(code):
				l.text += String.chr(code)
		_wait()
		if l.text != "":
			assert_eq(l.layers, 0, l.text)
			assert_true(batch._laid[l].ready, l.text)
	assert_true(batch._cells.has(glyph), "a letter on show is never thrown out")
	assert_eq(_letters(0).size(), 2)
	l.text = "a gate"
	batch._process(0.0)
	assert_eq(_letters(1).size(), 10, "nor are the plain ones")


func test_more_different_letters_than_the_atlas_holds_draw_themselves() -> void:
	var all: Array[Label3D] = []
	for from: int in range(0xC0, 0x2500, 16):
		var text := ""
		for code: int in range(from, from + 16):
			if batch._font.has_char(code):
				text += String.chr(code)
		if text != "":
			all.append(_label(text))
	_wait()
	for l: Label3D in all:
		assert_true(l.layers != 0 or batch._laid[l].ready, "%s is drawn one way or the other" % l.text)
	assert_true(all.any(func(l: Label3D) -> bool: return l.layers != 0))
	assert_eq(batch.draw_calls(), 1 + 2 * all.filter(func(l: Label3D) -> bool: return l.layers != 0).size())


func test_a_long_text_that_draws_itself_is_held_in_width_too() -> void:
	var l := _label("Gate 港 of the long harbour wall", Vector3(0, 0, -0.3))
	l.pixel_size = 0.0011
	batch._process(0.0)
	assert_eq(l.layers, TextBatch.LAYERS_OWN)
	assert_almost_eq(batch._laid[l].wide * l.scale.x / 0.3, TextBatch.WIDE_RAD, 0.001)
	assert_gt(batch._laid[l].wide, 0.3)
