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


func _view(calls: int, tris: int, complete := true) -> Dictionary:
	return {"draw_calls": calls, "triangles": tris, "complete": complete}


func test_the_shipping_gate_judges_the_worst_view() -> void:
	assert_true(Shipping.verdict({"a": _view(50, 100_000), "b": _view(3, 3)})["pass"])
	assert_false(Shipping.verdict({"a": _view(10, 10), "b": _view(51, 10)})["pass"], "a call too many")
	assert_false(Shipping.verdict({"a": _view(10, 100_001)})["pass"], "a triangle too many")
	assert_false(Shipping.verdict({"a": _view(10, 10, false)})["pass"], "a scene that did not fill proves nothing")
	assert_false(Shipping.verdict({})["pass"])
