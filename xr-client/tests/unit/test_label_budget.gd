extends "res://addons/gut/test.gd"

# ADR-2188 D5 (ADR-2186): the priority-ranked label budget, and ADR-2188 D4's
# highlight writer. The rules of the choice are tested in title_pick.rs; here it is made
# through the real gdext TitlePicker and BinaryProtocolClient.

const LabelBudget := preload("res://scripts/label_budget.gd")
const TextBatch := preload("res://scripts/text_batch.gd")
const HighlightWriter := preload("res://scripts/highlight_writer.gd")


func test_budget_and_pool_are_smaller_than_the_desktop_and_keep_the_old_pool() -> void:
	assert_eq(LabelBudget.DEFAULT_BUDGET, 8)
	assert_eq(LabelBudget.PINNED_MAX, 4)
	assert_eq(LabelBudget.POOL_SIZE, 12, "the pool the scene had before ADR-2188")
	assert_lt(LabelBudget.DEFAULT_BUDGET, 40, "ADR-2186's desktop overview tier is 40")
	# Worst-case draw calls: ranked = title only, pinned = title + detail.
	assert_eq(LabelBudget.DEFAULT_BUDGET + 2 * LabelBudget.PINNED_MAX, 16)


func test_fade_is_full_inside_and_zero_at_the_reach() -> void:
	assert_eq(LabelBudget.fade(0.3), 1.0)
	assert_eq(LabelBudget.fade(LabelBudget.LABEL_FULL_M), 1.0)
	assert_almost_eq(LabelBudget.fade(1.25), 0.5, 1e-6)
	assert_eq(LabelBudget.fade(LabelBudget.LABEL_REACH_M), 0.0)
	assert_eq(LabelBudget.fade(10.0, 10.0), 1.0, "a room ten times as wide")
	assert_almost_eq(LabelBudget.fade(12.5, 10.0), 0.5, 1e-6)


# --- ranking through the real client -------------------------------------------

func _client() -> RefCounted:
	assert_true(ClassDB.class_exists("BinaryProtocolClient"), "gdext library loaded")
	return BinaryProtocolClient.create()


func _v3(nodes: Array) -> PackedByteArray:
	var b := StreamPeerBuffer.new()
	b.big_endian = false
	b.put_u8(3)
	for n: Dictionary in nodes:
		b.put_u32(int(n["id"]))
		var p: Vector3 = n["pos"]
		b.put_float(p.x); b.put_float(p.y); b.put_float(p.z)
		b.put_float(0.0); b.put_float(0.0); b.put_float(0.0)
		b.put_float(0.0)
		b.put_32(-1)
		b.put_u32(0)
		b.put_float(0.0)
		b.put_u32(0)
		b.put_float(float(n["cen"]))
	return b.data_array


func _seeded() -> RefCounted:
	var client := _client()
	client.ingest_text(JSON.stringify({
		"type": "initialGraphLoad",
		"nodes": [
			{"id": 1, "label": "Hub", "metadata": {"quality_score": "0.9"}},
			{"id": 2, "label": "Mid", "metadata": {"quality_score": "0.9"}},
			{"id": 3, "label": "Leaf", "metadata": {"quality_score": "0.1"}},
			{"id": 4, "label": "", "metadata": {}},
			{"id": 5, "label": "Tie", "metadata": {"quality_score": "0.9"}},
		],
		"edges": [
			{"id": "a", "source_id": 2, "target_id": 1},
			{"id": "b", "source_id": 5, "target_id": 1},
			{"id": "c", "source_id": 5, "target_id": 3},
		],
		"timestamp": 1,
	}))
	client.ingest(_v3([
		{"id": 1, "pos": Vector3(0, 0, 0), "cen": 0.9},
		{"id": 2, "pos": Vector3(1, 0, 0), "cen": 0.5},
		{"id": 3, "pos": Vector3(2, 0, 0), "cen": 0.95},
		{"id": 4, "pos": Vector3(3, 0, 0), "cen": 1.0},
		{"id": 5, "pos": Vector3(4, 0, 0), "cen": 0.5},
	]))
	return client


# --- the highlight writer ------------------------------------------------------

class RecordingClient:
	extends RefCounted
	var calls: Array = []
	func set_highlight_ids(bit: int, ids: PackedInt32Array) -> bool:
		calls.append([bit, ids])
		return true


# The titled nodes of `client`'s volume, in order, for an eye that sees them all.
func _titled(client: RefCounted, budget: int, texts := PackedFloat32Array()) -> PackedInt32Array:
	var picker: RefCounted = ClassDB.instantiate(&"TitlePicker")
	# The nodes stand in a row a metre apart; drawn half as far, 3 m off.
	var xf := Transform3D(Basis.from_scale(Vector3.ONE * 0.5), Vector3(-1.0, 0.0, -3.0))
	var shown: int = picker.pick([client], [xf], PackedInt64Array([0b1111]), PackedFloat32Array([0.01]), Vector2(0.7, 1.9),
		PackedInt32Array(), PackedInt32Array(), true, budget, 5.0, Transform3D.IDENTITY, 1.0, 1.0, texts)
	assert_eq(shown, picker.ids().size())
	assert_eq(shown, picker.places().size())
	assert_eq(picker.pinned_count(), 0)
	return picker.ids()


func test_rank_is_centrality_then_degree_and_drops_unlabelled() -> void:
	# 4 has no label; 3 (0.95) > 1 (0.9) > {2, 5} at 0.5, where 5 has degree 2 > 2's 1.
	assert_eq(_titled(_seeded(), 8), PackedInt32Array([3, 1, 5, 2]))
	assert_eq(_titled(_seeded(), 2), PackedInt32Array([3, 1]), "no more than the budget")


func test_a_title_keeps_clear_of_a_name() -> void:
	# Node 1 stands at x = -1; the name is over it.
	var name_there := PackedFloat32Array([-1.0, 0.02, -3.0, 0.02, 0.2, 0.05])
	assert_eq(_titled(_seeded(), 8, name_there), PackedInt32Array([3, 5, 2]))


func test_a_greyed_node_gets_no_label() -> void:
	var client := _seeded()
	client.handle_settings_text(JSON.stringify({
		"type": "settingsUpdated", "category": "nodeFilter", "updatedBy": "peer", "timestamp": 10,
		"settings": {"enabled": true, "qualityThreshold": 0.5, "filterByQuality": true,
			"filterByAuthority": false, "filterMode": "and", "includeLinkedPages": true},
	}))
	client.build_node_buffer(PackedInt32Array([1, 2, 3, 4, 5]), 1.0, 0.7, 1.9)
	assert_eq(int(client.highlight_level_of(3)), 0)
	assert_eq(_titled(client, 8), PackedInt32Array([1, 5, 2]), "the filtered-out leaf drops from the ranking (ADR-2183 D3)")


func test_rust_shrinks_a_near_text_as_the_batch_draws_it() -> void:
	var picker: RefCounted = ClassDB.instantiate(&"TitlePicker")
	for tall: float in [0.01, 0.0192, 0.04]:
		for wide: float in [0.0, 0.05, 0.4]:
			for dist: float in [0.05, 0.3, 0.8, 3.0]:
				assert_almost_eq(picker.near_scale(tall, wide, dist), TextBatch.near_scale(tall, wide, dist), 1e-5)


func test_writer_calls_rust_only_when_the_ids_change() -> void:
	var w: RefCounted = HighlightWriter.new()
	var c := RecordingClient.new()
	assert_true(w.write(&"vc", c, HighlightWriter.HOVERED, PackedInt32Array([7])))
	assert_false(w.write(&"vc", c, HighlightWriter.HOVERED, PackedInt32Array([7])), "same hover: no call")
	assert_true(w.write(&"vc", c, HighlightWriter.HOVERED, PackedInt32Array()))
	assert_false(w.write(&"vc", c, HighlightWriter.FILTERED_OUT, PackedInt32Array([1])), "the filters own that bit")
	assert_eq(c.calls.size(), 2)
	w.forget(&"vc")
	assert_true(w.write(&"vc", c, HighlightWriter.HOVERED, PackedInt32Array()), "after a reset the write goes out again")


func test_neighbours_are_direct_unique_and_capped() -> void:
	var pairs := PackedInt32Array([1, 2, 3, 1, 1, 2, 4, 5, 1, 1, 6, 1])
	assert_eq(HighlightWriter.neighbours_of(pairs, 1), PackedInt32Array([2, 3, 6]))
	assert_eq(HighlightWriter.neighbours_of(pairs, 1, 2), PackedInt32Array([2, 3]))
	assert_eq(HighlightWriter.neighbours_of(pairs, 9), PackedInt32Array())


func test_hover_holds_briefly_after_the_ray_leaves() -> void:
	assert_true(HighlightWriter.hover_live(1000, 1000 + HighlightWriter.HOVER_HOLD_MS))
	assert_false(HighlightWriter.hover_live(1000, 1001 + HighlightWriter.HOVER_HOLD_MS))
	assert_false(HighlightWriter.hover_live(-1, 0))


func test_bits_match_the_rust_mask() -> void:
	var src: String = FileAccess.get_file_as_string("res://rust/src/highlight.rs")
	for pair: Array in [["SELECTED", 0], ["HOVERED", 1], ["SEARCH_HIT", 2], ["FILTERED_OUT", 3], ["FOCUS_NEIGHBOUR", 4]]:
		assert_true(src.contains("pub const %s: u8 = 1 << %d;" % [pair[0], pair[1]]), "%s is bit %d in Rust" % pair)
	assert_eq(HighlightWriter.SELECTED, 1)
	assert_eq(HighlightWriter.HOVERED, 2)
	assert_eq(HighlightWriter.SEARCH_HIT, 4)
	assert_eq(HighlightWriter.FILTERED_OUT, 8)
	assert_eq(HighlightWriter.FOCUS_NEIGHBOUR, 16)


func test_the_client_finds_selection_neighbours_in_rust() -> void:
	var client := _seeded()
	assert_eq(client.neighbours_of(1, 64), PackedInt32Array([2, 5]))
	assert_eq(client.neighbours_of(1, 1), PackedInt32Array([2]), "capped")
	assert_eq(HighlightWriter.neighbours_for(client, 5), PackedInt32Array([1, 3]), "the writer uses the Rust path")


# --- standing clear of the sphere, and every volume labelled ----------------------


# 200 ontology nodes crowd the eye in graph space; both volumes must still be labelled.
func test_every_visible_volume_gets_labels() -> void:
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(scene)
	await get_tree().process_frame
	scene.set_physics_process(false)
	var nodes: Array = []
	var frame: Array = []
	for i: int in 220:
		var ont: bool = i < 200
		var rad: float = 1.0 if ont else 3.0
		nodes.append({"id": i + 1, "label": "N%d" % (i + 1)})
		frame.append({"id": (i + 1) | (0x04000000 if ont else 0x40000000), "cen": 0.5,
			"pos": Vector3(cos(i * 2.4), sin(i * 1.7), sin(i * 2.4)) * rad})
	var client: RefCounted = scene._vc_conn.client
	client.ingest_text(JSON.stringify({"type": "initialGraphLoad", "nodes": nodes, "edges": [], "timestamp": 1}))
	client.ingest(_v3(frame))
	var cam: XRCamera3D = scene.get_node("XROrigin3D/XRCamera3D")
	cam.current = true
	var step := func() -> void:
		for i: int in 40:
			scene._vc_conn._open = false
			scene._vc_conn._connected = true
			scene._physics_process(0.016)
	step.call()
	for vid: StringName in [&"ontology", &"knowledge"]:
		var at: Vector3 = scene._volumes[vid].global_position
		cam.global_transform = Transform3D(Basis.looking_at(at - Vector3(0.0, 1.5, 0.0)), at + (Vector3(0.0, 1.5, 0.0) - at).normalized() * 0.9)
		scene._update_proximity_labels()
		var in_box: int = 0
		var shown: int = 0
		for a: Node3D in scene._label_pool:
			if a.visible:
				shown += 1
				if a.global_position.distance_to(at) < 0.8:
					in_box += 1
		assert_gt(in_box, 0, "%s is labelled in its own box" % vid)
		assert_lte(shown, LabelBudget.POOL_SIZE, "one budget for all volumes")
	scene.queue_free()
	await get_tree().process_frame
