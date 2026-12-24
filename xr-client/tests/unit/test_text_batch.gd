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
	var laid: Array = batch._laid[l]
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
	assert_eq(batch.draw_calls(), 0)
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
	for conn: Node in scene._conns.values():
		conn.close()
	scene._presence_client.close()
	scene.queue_free()
	await wait_process_frames(1)


func _view(calls: int, tris: int, complete := true) -> Dictionary:
	return {"draw_calls": calls, "triangles": tris, "complete": complete}


func test_the_shipping_gate_judges_the_worst_view() -> void:
	assert_true(Shipping.verdict({"a": _view(50, 100_000), "b": _view(3, 3)})["pass"])
	assert_false(Shipping.verdict({"a": _view(10, 10), "b": _view(51, 10)})["pass"], "a call too many")
	assert_false(Shipping.verdict({"a": _view(10, 100_001)})["pass"], "a triangle too many")
	assert_false(Shipping.verdict({"a": _view(10, 10, false)})["pass"], "a scene that did not fill proves nothing")
	assert_false(Shipping.verdict({})["pass"])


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
	assert_almost_eq(batch._laid[long][2] * _size(1).x / 0.3, TextBatch.WIDE_RAD, 0.001)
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
