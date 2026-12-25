extends "res://addons/gut/test.gd"

# What the wheel offers for each kind of node (scripts/node_menu.gd), and pins, which count only
# when the server has said so.

const RadialMenuScript := preload("res://scripts/radial_menu.gd")

var _scene: Node3D
var _fake: FakeClient


class FakeClient:
	extends RefCounted
	var asked: Array = []
	var up: bool = true
	var classes: Dictionary = {}
	var pages: Dictionary = {}

	func class_of(id: int) -> int:
		return int(classes.get(id, 0))

	func label_of(id: int) -> String:
		return "Node %d" % id

	func meta_id_of(id: int) -> String:
		return pages.get(id, "")

	func node_of_page(page: String) -> int:
		return pages.find_key(page) if page in pages.values() else -1

	func send_node_pin(id: int, pin: bool) -> bool:
		if up:
			asked.append([id, pin])
		return up

	func close() -> void:
		pass


func before_each() -> void:
	_scene = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(_scene)
	await get_tree().process_frame
	_scene.set_physics_process(false)
	_scene._vc_conn.close()
	_fake = FakeClient.new()
	_scene._binary_client = _fake
	_scene.hud.flash_notice("", 0.0)


func after_each() -> void:
	_scene.queue_free()
	await get_tree().process_frame


func _item(id: int, slot: String, relations: Variant = []) -> Dictionary:
	for it: Dictionary in _scene._node_menu.items(id, relations):
		if it["slot"] == slot:
			return it
	return {}


func test_each_action_has_a_place_of_its_own_and_words() -> void:
	_fake.classes = {2: 1, 3: 2}
	for id: int in [1, 2, 3]:
		var seen: Dictionary = {}
		for it: Dictionary in _scene._node_menu.items(id, []):
			assert_true(RadialMenuScript.SLOTS.has(it["slot"]), it["slot"])
			assert_false(seen.has(it["slot"]), "one action a place")
			seen[it["slot"]] = true
			assert_gt(str(it["label"]).length(), 3, "words, not signs")
		assert_eq(_item(id, "upper_right")["action"], "teleport:%d" % id, "the same place for every kind")
		assert_eq(_item(id, "bottom")["action"], "close")
	assert_eq(_item(1, "top")["label"], "Open page")
	for slot: String in ["top", "left", "upper_left"]:
		assert_eq(_item(3, slot), {}, "an agent has no page and is not laid out: %s stays empty" % slot)


func test_arranging_for_all_asks_twice_unless_surely_alone() -> void:
	var before: Callable = _item(3, "upper_left")["again"]
	assert_string_contains(before.call(), "may be here", "the room has not answered yet")
	_scene._presence_client.emit_signal("connection_changed", true)
	assert_string_contains(before.call(), "may be here", "connected, but nothing said of who is there")
	_scene._presence_client.emit_signal("participants_changed", "[]")
	assert_eq(before.call(), "", "alone: one press, on a wheel that was open already")
	_scene._presence_client.emit_signal("participants_changed", JSON.stringify([{"did": "did:nostr:aa", "name": "Ada", "surface": "desk"}]))
	assert_string_contains(before.call(), "everyone")
	_scene._presence_client.emit_signal("participants_changed", "{}")
	assert_string_contains(before.call(), "may be here")
	_scene._presence_client.emit_signal("participants_changed", "[]")
	_scene._presence_client.emit_signal("connection_changed", false)
	assert_string_contains(before.call(), "may be here", "the room is lost")
	_scene._presence_client.emit_signal("participants_changed", "[]")
	_scene._connect_presence()
	assert_string_contains(before.call(), "may be here", "joining anew")
	_scene.hud.set_room("")
	assert_eq(before.call(), "", "there is no room")


func test_marking_offers_the_way_back() -> void:
	assert_eq(_item(1, "lower_left")["action"], "qb_mark:1")
	_scene._query.mark(1)
	assert_eq(_item(1, "lower_left")["action"], "qb_unmark:1")


func test_relations_say_whether_there_are_any() -> void:
	assert_eq(_item(1, "lower_right", null)["why"], "reading…")
	assert_eq(_item(1, "lower_right", [])["why"], "none")
	assert_eq(_item(1, "lower_right", "not available")["why"], "not available")
	var some: Dictionary = _item(1, "lower_right", [{}, {}])
	assert_false(some.has("why"))
	assert_string_contains(some["label"], "2 kinds")


func test_a_pin_counts_when_the_server_says_so() -> void:
	assert_eq(_item(1, "left")["action"], "pin:1")
	assert_string_contains(_item(1, "left")["label"], "for everyone")
	_scene._on_radial_item_selected("pin:1")
	assert_eq(_fake.asked, [[1, true]])
	assert_true(_scene._node_menu.pinned.is_empty(), "not yet")
	assert_eq(_item(1, "left")["why"], "asking…")
	_scene._on_graph_text(JSON.stringify({"type": "nodePinAck", "data": {"nodeId": 1}}))
	assert_eq(_item(1, "left")["action"], "unpin:1")
	assert_eq(_scene._pinned_ids_csv(), "1", "and folding leaves it alone")
	assert_string_contains(_scene.hud._notice_text, "for everyone")
	_scene._on_radial_item_selected("unpin:1")
	_scene._on_graph_text(JSON.stringify({"type": "nodeUnpinAck", "data": {"nodeId": 1}}))
	assert_eq(_fake.asked, [[1, true], [1, false]])
	assert_eq(_item(1, "left")["action"], "pin:1")


func test_a_refused_pin_says_why_from_then_on() -> void:
	_scene._on_radial_item_selected("pin:1")
	_scene._on_graph_text(JSON.stringify({"type": "layoutWriteRefused", "data": {"action": "nodePin", "nodeId": 1, "requires": "editor", "message": "Pinning needs the Editor role."}}))
	assert_eq(_item(1, "left")["why"], "not your role")
	assert_eq(_item(2, "left")["why"], "not your role", "the server says it once only")
	_scene._node_menu.reset()
	assert_false(_item(1, "left").has("why"), "another connection, another role perhaps")


func test_a_pin_nobody_answers_is_given_up_aloud() -> void:
	_scene._on_radial_item_selected("pin:1")
	_scene._node_menu.step()
	assert_eq(_item(1, "left")["why"], "asking…")
	_scene._node_menu._asked[1]["due"] = -1
	_scene._node_menu.step()
	assert_false(_item(1, "left").has("why"))
	assert_string_contains(_scene.hud._notice_text, "did not answer")
	_scene._on_graph_text(JSON.stringify({"type": "nodePinAck", "data": {"nodeId": 1}}))
	assert_eq(_item(1, "left")["action"], "unpin:1", "a late answer still counts")


# The server loads the graph again and numbers the pages anew (ADR-2169 item 13).
func test_a_pin_stays_with_its_page_when_the_numbers_change() -> void:
	_fake.pages = {1: "Gate", 2: "Wall"}
	_scene._on_radial_item_selected("pin:1")
	_scene._on_graph_text(JSON.stringify({"type": "nodePinAck", "data": {"nodeId": 1}}))
	_scene._on_radial_item_selected("pin:2")  # and this is answered after the numbers have changed
	_fake.pages = {1: "Wall", 3: "Gate"}
	_scene._node_menu.keep_known()
	assert_eq(_item(3, "left")["action"], "unpin:3")
	assert_eq(_item(1, "left")["action"], "pin:1", "another page has the number")
	assert_eq(_item(1, "left")["why"], "asking…")
	assert_eq(_scene._pinned_ids_csv(), "3")
	_scene._on_graph_text(JSON.stringify({"type": "nodePinAck", "data": {"nodeId": 2}}))
	assert_eq(_scene._node_menu.pinned, {"Gate": 3, "Wall": 1})
	_fake.pages = {1: "Wall"}
	_scene._node_menu.keep_known()
	assert_eq(_scene._node_menu.pinned, {"Wall": 1}, "a page that leaves the graph loses its pin")


func test_a_page_that_left_the_graph_before_the_answer_is_not_named() -> void:
	_fake.pages = {1: "Gate"}
	_scene._on_radial_item_selected("pin:1")
	_fake.pages = {}
	_scene._node_menu.keep_known()
	_scene._node_menu._asked[1]["due"] = -1
	_scene._node_menu.step()
	assert_eq(_scene.hud._notice_text, "")
	_scene._on_graph_text(JSON.stringify({"type": "nodePinAck", "data": {"nodeId": 1}}))
	assert_eq(_scene._node_menu.pinned, {})
	assert_eq(_scene.hud._notice_text, "")


func test_a_page_that_is_not_there_says_nothing_about_the_wearers_role() -> void:
	_scene._on_radial_item_selected("pin:1")
	_scene._on_graph_text(JSON.stringify({"type": "layoutWriteRefused", "data": {"action": "nodePin", "nodeId": 1,
			"requires": "page_in_graph", "message": "This page is not in the graph."}}))
	assert_false(_item(1, "left").has("why"))
	assert_false(_item(2, "left").has("why"))
	assert_string_contains(_scene.hud._notice_text, "not in the graph")


func _pinned_one() -> void:
	_scene._on_radial_item_selected("pin:1")
	_scene._on_graph_text(JSON.stringify({"type": "nodePinAck", "data": {"nodeId": 1}}))


func _refuse(action: String, requires: Variant, message: String) -> void:
	_scene._on_graph_text(JSON.stringify({"type": "layoutWriteRefused",
			"data": {"action": action, "nodeId": 1, "requires": requires, "message": message}}))


# The server says `page_in_graph` both of a page that has gone and while it cannot read the graph.
func test_a_busy_server_does_not_end_a_pin() -> void:
	_pinned_one()
	_scene._on_radial_item_selected("unpin:1")
	_refuse("nodeUnpin", "page_in_graph", "The server is busy with the graph. Try again in a moment.")
	assert_eq(_item(1, "left")["action"], "unpin:1", "still pinned, and can still be let go")
	assert_false(_item(1, "left").has("why"))
	assert_string_contains(_scene.hud._notice_text, "Try again")
	_scene._on_radial_item_selected("unpin:1")
	_scene._on_graph_text(JSON.stringify({"type": "nodeUnpinAck", "data": {"nodeId": 1}}))
	assert_eq(_item(1, "left")["action"], "pin:1")


func test_an_unpin_nobody_answers_leaves_the_pin_known() -> void:
	_pinned_one()
	_scene._on_radial_item_selected("unpin:1")
	_scene._node_menu._asked[1]["due"] = -1
	_scene._node_menu.step()
	assert_eq(_item(1, "left")["action"], "unpin:1")
	assert_false(_item(1, "left").has("why"))


func test_only_a_refusal_that_names_a_role_is_about_the_role() -> void:
	for requires: Variant in [null, "", "something_new", "page_in_graph"]:
		_scene._on_radial_item_selected("pin:1")
		_refuse("nodePin", requires, "No.")
		assert_false(_item(1, "left").has("why"), str(requires))
	for requires: String in ["editor", "writable_server"]:
		_scene._on_radial_item_selected("pin:1")
		_refuse("nodePin", requires, "")
		assert_eq(_item(1, "left").get("why", ""), "not your role", requires)
		_scene._node_menu.reset()


# An answer names only a number, so two requests never wait under one.
func test_a_number_that_awaits_an_answer_is_not_asked_about_another_page() -> void:
	for gone: bool in [false, true]:
		_fake.asked.clear()
		_fake.pages = {1: "Gate"}
		_scene._on_radial_item_selected("pin:1")
		_fake.pages = {1: "Wall"} if gone else {1: "Wall", 3: "Gate"}
		_scene._node_menu.keep_known()
		_scene._on_radial_item_selected("pin:1")
		assert_eq(_fake.asked, [[1, true]], "Wall has to wait")
		assert_string_contains(_scene.hud._notice_text, "another page")
		_scene._on_graph_text(JSON.stringify({"type": "nodePinAck", "data": {"nodeId": 1}}))
		assert_eq(_scene._node_menu.pinned, {} if gone else {"Gate": 3})
		_scene._on_radial_item_selected("pin:1")
		_scene._on_graph_text(JSON.stringify({"type": "nodePinAck", "data": {"nodeId": 1}}))
		assert_eq(_scene._node_menu.pinned, {"Wall": 1} if gone else {"Gate": 3, "Wall": 1})
		_scene._node_menu.reset()


func test_a_lost_answer_holds_the_next_page_back_for_eight_seconds_only() -> void:
	_fake.pages = {1: "Gate"}
	_scene._on_radial_item_selected("pin:1")
	assert_almost_eq(_scene._node_menu._asked[1]["due"], Time.get_ticks_msec() + 8000, 1000)
	_fake.pages = {1: "Wall"}
	_scene._node_menu.keep_known()
	_scene._on_radial_item_selected("pin:1")
	assert_eq(_fake.asked.size(), 1)
	_scene._node_menu._asked[1]["due"] = -1
	_scene._node_menu.step()
	_scene._on_radial_item_selected("pin:1")
	assert_eq(_fake.asked.size(), 2)
	_scene._on_graph_text(JSON.stringify({"type": "nodePinAck", "data": {"nodeId": 1}}))
	assert_eq(_scene._node_menu.pinned, {"Wall": 1})


func test_a_late_answer_to_the_opposite_request_is_not_taken_for_this_one() -> void:
	_pinned_one()
	_scene._on_radial_item_selected("unpin:1")
	_scene._on_graph_text(JSON.stringify({"type": "nodePinAck", "data": {"nodeId": 1}}))
	assert_eq(_item(1, "left")["why"], "asking…")
	_refuse("nodePin", "editor", "No.")
	assert_eq(_item(1, "left")["why"], "asking…")


# Pinned and unpinned before the server has answered at all.
func test_a_refused_unpin_leaves_the_pin_before_it_known() -> void:
	for late: bool in [false, true]:
		_fake.pages = {1: "Gate"}
		_scene._node_menu.ask(1, true)
		_scene._node_menu.ask(1, false)
		if not late:
			_scene._node_menu.answered(1, true)
		_refuse("nodeUnpin", "page_in_graph", "The server is busy with the graph. Try again in a moment.")
		if late:
			_scene._node_menu.answered(1, true)
		assert_eq(_scene._node_menu.pinned, {"Gate": 1}, "the pin's answer came %s the refusal" % ("after" if late else "before"))
		assert_eq(_item(1, "left")["action"], "unpin:1")
		assert_false(_item(1, "left").has("why"))
		_scene._node_menu.reset()


func test_an_unpin_that_is_done_ends_the_pin_before_it() -> void:
	_scene._node_menu.ask(1, true)
	_scene._node_menu.ask(1, false)
	_scene._node_menu.answered(1, true)
	_scene._node_menu.answered(1, false)
	assert_eq(_scene._node_menu.pinned, {})
	# Both refused: nothing was ever pinned.
	_scene._node_menu.ask(1, true)
	_scene._node_menu.ask(1, false)
	_refuse("nodePin", "page_in_graph", "No.")
	_refuse("nodeUnpin", "page_in_graph", "No.")
	assert_eq([_scene._node_menu.pinned, _scene._node_menu._asked], [{}, {}])


# The number has gone to another page between the two.
func test_an_earlier_answer_counts_for_the_page_it_was_asked_of() -> void:
	_fake.pages = {1: "Gate"}
	_scene._node_menu.ask(1, true)
	_scene._node_menu._asked[1]["due"] = INF
	_fake.pages = {1: "Wall", 3: "Gate"}
	_scene._node_menu.ask(1, false)
	_scene._node_menu.answered(1, true)
	assert_eq(_scene._node_menu.pinned, {"Gate": 3})


func test_an_answer_to_nothing_asked_pins_nothing() -> void:
	_scene._on_graph_text(JSON.stringify({"type": "nodePinAck", "data": {"nodeId": 1}}))
	assert_true(_scene._node_menu.pinned.is_empty())


func test_not_connected_nothing_is_pinned() -> void:
	_fake.up = false
	_scene._on_radial_item_selected("pin:1")
	assert_string_contains(_scene.hud._notice_text, "Not connected")
	assert_false(_item(1, "left").has("why"))


# Among its neighbours the node the menu is for has a ring, and the card with its name points to it.
func test_the_node_whose_menu_is_open_is_marked_until_it_closes() -> void:
	var marks: Node3D = _scene._marks()
	marks.show_people([{"did": "did:nostr:ada", "name": "Ada", "surface": "desk", "selected": 7}])
	var balls: MultiMesh = marks._balls.multimesh
	assert_eq(balls.visible_instance_count, 1)
	marks.point_out(7)
	assert_true(marks.drawn())
	assert_eq(balls.visible_instance_count, 2, "one more in the same draw call")
	assert_gt(marks.menu_radius(0.05, 1), marks.ball_radius(0.05, 0), "round Ada's mark, not in it")
	marks.show_people([])
	assert_eq(balls.visible_instance_count, 1, "Ada has gone, the menu has not")
	marks.point_out(-1)
	assert_eq(balls.visible_instance_count, 0)
	assert_false(marks.drawn())


func test_the_name_points_to_the_node_and_a_list_points_nowhere() -> void:
	var menu: Node3D = _scene._radial
	menu.open([{"slot": "top", "label": "Go there", "action": "x"}], Vector3.ZERO, "Violet Gate")
	assert_true(menu._tip.visible)
	assert_lt(menu._tip.polygon[0].y, menu._plate.position.y, "from the card up")
	menu.open([{"label": "Violet Gate", "action": "x"}], Vector3.ZERO, "Go to")
	assert_false(menu._tip.visible)


# The menu stands on the way to what it is for, never far off, and always the same size to the eye.
func test_a_menu_is_in_reach_and_as_large_near_as_far() -> void:
	var eye: Vector3 = _scene._find_xr_camera().global_position
	for far: float in [0.2, 1.0, 9.0]:
		_scene.open_menu([{"slot": "bottom", "label": "Close", "action": "close"}], eye + Vector3(0.0, 0.0, -far), "A")
		var d: float = _scene._radial.global_position.distance_to(eye)
		assert_between(d, 0.44, _scene.MENU_FAR_M + 0.01)
		assert_almost_eq(_scene._radial.scale.x / d, _scene.MENU_SCALE, 0.001)
		assert_gt(_scene._radial.global_basis.z.normalized().dot((eye - _scene._radial.global_position).normalized()), 0.99, "faces the wearer")
	_scene._on_radial_item_selected("close")
