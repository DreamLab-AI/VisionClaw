extends "res://addons/gut/test.gd"

# Nothing keeps the name or the number of a node that the present graph does not have: not Back's
# hint, not the rows of Find, not marks, pins, menus, notices or the open page.

var _scene: Node3D
var _hud: Node3D
var _fake: FakeClient


class FakeClient:
	extends RefCounted
	var names: Dictionary = {}   # id → label
	var vars: Dictionary = {}

	func node_count() -> int:
		return names.size()

	func label_of(id: int) -> String:
		return names.get(id, "")

	func meta_id_of(id: int) -> String:
		return str(names.get(id, "")).to_lower()

	func class_of(_id: int) -> int:
		return 0

	func can_find(id: int, _classes: int) -> bool:
		return names.has(id)

	func top_labels(most: int) -> PackedInt32Array:
		return PackedInt32Array(names.keys().slice(0, most))

	func find_named(wanted: String, _classes: int) -> Dictionary:
		var ids := PackedInt32Array(names.keys().filter(func(id: int) -> bool: return wanted in str(names[id]).to_lower()))
		return {"ids": ids, "total": ids.size(), "sure": false}

	func node_position(_id: int) -> Vector3:
		return Vector3.ZERO

	func get_edges() -> PackedInt32Array:
		return PackedInt32Array()

	func get_edge_types() -> PackedStringArray:
		return PackedStringArray()

	func set_query_var(id: int, colour: int) -> void:
		vars[id] = colour

	func clear_query_var(id: int) -> void:
		vars.erase(id)

	func clear_query_vars() -> void:
		vars.clear()

	func close() -> void:
		pass


func before_each() -> void:
	_scene = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(_scene)
	await get_tree().process_frame
	_scene.set_physics_process(false)
	for conn: Node in _scene._conns.values():
		conn.close()
	_hud = _scene.hud
	_hud.flash_notice("", 0.0)
	_fake = FakeClient.new()
	_scene._binary_client = _fake
	_graph({7: "Violet Gate", 8: "North Gate"})


func after_each() -> void:
	_scene.queue_free()
	await get_tree().process_frame


# A topology comes with these nodes.
func _graph(names: Dictionary) -> void:
	_fake.names = names
	_scene._on_topology_updated(0)


func _rows() -> Array:
	return _hud.find_pages.name_list.get_children().map(func(b: Button) -> String: return b.text)


func _back_hint() -> String:
	return str(_hud._back.get_meta("hint"))


func _go(id: int) -> void:
	_scene._history.push("going to a node", &"", func() -> void: pass, Callable(), _scene._node_ref(id))
	_scene._sync_back()


func test_back_does_not_name_a_page_the_graph_no_longer_has() -> void:
	_go(7)
	assert_string_contains(_back_hint(), "Violet Gate")
	_scene._clear_graph_mirror()
	assert_false("Violet" in _back_hint(), "while there is no graph")
	_graph({7: "Somebody Else's Page"})
	assert_string_contains(_back_hint(), "going to a node")
	assert_false("Violet" in _back_hint(), "nor in one without it")
	assert_false("Somebody" in _back_hint(), "nor what has its number now")
	assert_false(_hud._back.disabled, "the way back is still there")
	_graph({7: "Violet Gate"})
	assert_string_contains(_back_hint(), "Violet Gate")


func test_a_reload_without_the_page_takes_its_row_away_and_an_old_press_selects_nothing() -> void:
	_scene._on_find("find_name:gate")
	assert_eq(_rows(), ["Violet Gate", "North Gate"])
	_graph({7: "Somebody Else's Page", 8: "North Gate"})
	assert_eq(_rows(), ["North Gate"])
	_scene._on_find("find_go:7")
	assert_eq(_scene._sel_node, -1, "the number means another page now")
	assert_string_contains(_hud._notice_text, "no longer there")


func test_a_node_that_goes_between_the_list_and_the_press_is_not_gone_to() -> void:
	_scene._on_find("find_top")
	_fake.names[7] = "Another"  # before any signal says so
	_scene._on_find("find_go:7")
	assert_eq(_scene._sel_node, -1)
	assert_eq(_rows(), ["Another", "North Gate"], "and the list is read anew")


func test_a_lost_connection_and_another_server_clear_the_found_names() -> void:
	_scene._on_find("find_name:gate")
	_scene._clear_graph_mirror()
	assert_eq(_rows(), [])
	_graph({7: "Violet Gate"})
	assert_eq(_rows(), ["Violet Gate"], "the same search, of the present graph")
	_go(7)
	_scene._mark_query_var(7)
	_scene._say_of_node("Going to Violet Gate.")
	_hud.show_case("case-7", "Share “Violet Gate”?")
	_scene.use_server()
	assert_eq(_rows(), [])
	assert_eq(_hud.find_pages.name_status.text, _scene.NO_GRAPH)
	assert_true(_hud._back.disabled)
	assert_eq(_scene._query.marked_ids(), [])
	assert_eq(_hud._notice_text, "")
	assert_eq(_hud.decisions.cases, {})
	assert_false(_hud.intervention_panel.visible)
	_graph({7: "Violet Gate"})
	assert_string_contains(_hud.find_pages.name_status.text, "best-connected", "nor is the last person's search asked again")


func test_find_opened_before_the_graph_fills_when_it_comes() -> void:
	_scene._clear_graph_mirror()
	_scene._on_find("find_top")
	assert_eq(_hud.find_pages.name_status.text, _scene.NO_GRAPH)
	_graph({})
	assert_eq(_hud.find_pages.name_status.text, _scene.NO_GRAPH, "names, but no places yet")
	_fake.names = {7: "Violet Gate"}
	_scene._physics_process(0.1)
	_scene._physics_process(0.6)
	assert_eq(_rows(), ["Violet Gate"])
	assert_string_contains(_hud.find_pages.name_status.text, "best-connected")


func test_marks_pins_and_the_open_page_stay_with_their_node_only() -> void:
	_scene._mark_query_var(7)
	_scene._mark_query_var(8)
	_scene._node_menu.pinned = {_scene._node_menu._page(7): 7, _scene._node_menu._page(8): 8}
	_scene._document_node = _scene._node_ref(7)
	_hud.document_panel.visible = true
	_fake.vars.clear()
	_graph({7: "Somebody Else's Page", 8: "North Gate"})
	assert_eq(_scene._query.marked_ids(), [8])
	assert_eq(_fake.vars.keys(), [8], "still drawn as marked")
	assert_eq(_scene._node_menu.pinned.values(), [8])
	assert_false(_hud.document_panel.visible)


func test_a_menu_and_a_notice_about_a_node_go_with_the_graph() -> void:
	_scene._radial_node_id = 7
	_scene.open_menu([{"slot": "bottom", "label": "Close", "action": "close"}], Vector3(0.0, 1.0, -2.0), "Violet Gate")
	_scene._say_of_node("Going to Violet Gate.")
	_scene._relations_cache[7] = []
	_scene._clear_graph_mirror()
	assert_false(_scene._radial.visible)
	assert_eq(_scene._radial_node_id, -1)
	assert_eq(_scene._relations_cache, {})
	assert_eq(_hud._notice_text, "")
	_hud.flash_notice("Something else")
	_scene._clear_graph_mirror()
	assert_eq(_hud._notice_text, "Something else", "one that names no node stays")


func _tags() -> Array:
	return _scene._label_pool.filter(func(a: Node3D) -> bool: return a.visible) \
			.map(func(a: Node3D) -> String: return (a.get_node("Title") as Label3D).text)


func test_the_tag_of_a_marked_node_goes_with_the_connection() -> void:
	var real: RefCounted = _scene._vc_conn.client
	real.ingest_text(JSON.stringify({"type": "initialGraphLoad", "edges": [],
			"nodes": [{"id": 7, "label": "Violet Gate", "type": "page"}]}))
	var b := PackedByteArray([3])
	b.resize(53)
	b.encode_u32(1, 0x40000000 | 7)
	real.ingest(b)
	(_scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).current = true
	_scene._vc_conn._connected = true
	_scene._find_xr_camera().look_at(_scene._content_xf(&"knowledge") * real.node_position(7))
	_scene._mark_query_var(7)
	_scene._badges_placed = false
	_scene._do_a_chore(0.011)
	assert_true(_tags().any(func(t: String) -> bool: return "?v1" in t), "precondition: %s" % [_tags()])
	_scene._forget_node_names()
	assert_false(_tags().any(func(t: String) -> bool: return "?v1" in t), str(_tags()))


# ADR-2268 decision 9: titles are never chosen in the step that places the badges, also when a
# node is marked in the menu.
func test_marking_a_node_leaves_the_titles_to_a_step_without_badges() -> void:
	var scene: Node3D = load("res://scenes/GraphScene.tscn").instantiate()
	add_child(scene)
	await get_tree().process_frame
	scene.set_physics_process(false)
	scene._chores.clear()
	scene._label_accum = 0.0
	for act: Callable in [scene._mark_query_var.bind(7), scene._unmark_query_var.bind(7), scene._clear_query]:
		act.call()
		assert_eq(scene._chores.count(scene._update_proximity_labels), 1, "queued, once")
	scene._badges_placed = true
	scene._do_a_chore(0.011)
	assert_eq(scene._chores.count(scene._update_proximity_labels), 1, "badges were placed in this step")
	scene._do_a_chore(0.011)
	assert_eq(scene._chores.count(scene._update_proximity_labels), 0, "done in the next")
	scene.queue_free()
	await get_tree().process_frame
