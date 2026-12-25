extends "res://addons/gut/test.gd"

# Memory search from the headset (scripts/memory_search.gd + the Query page's
# Memory mode in hud.gd). Presets → POST /api/memory-cloud/query (signed with
# GraphScene._auth_headers) → hit list on the HUD and a "sidecar top-k" route
# through the real MemoryRoute gate on the real memory cloud layer. No
# network: the POST door is replaced by a recorder and responses are fed to
# the completion handler.

const Layer := preload("res://scripts/memory_cloud_layer.gd")
const SearchScript := preload("res://scripts/memory_search.gd")
const LayerTests := preload("res://tests/unit/test_memory_cloud_layer.gd")
const TABS := "HudViewport/HudControl/Root/Tabs"
const OK_RESULT := HTTPRequest.RESULT_SUCCESS


class RecordingSearch:
	extends "res://scripts/memory_search.gd"
	var posts: Array = []
	var accept: bool = true
	func _post(url: String, headers: PackedStringArray, body: String) -> bool:
		if not accept:
			return false
		posts.append({"url": url, "headers": headers, "body": body})
		return true


func _fixture_text() -> String:
	return FileAccess.get_file_as_string("res://rust/tests/fixtures/memory_query_response.json")


func _make_hud() -> Node3D:
	var hud: Node3D = (load("res://scenes/HUD.tscn") as PackedScene).instantiate()
	add_child(hud)
	await get_tree().process_frame
	await get_tree().process_frame
	return hud


func _make_layer(sid: String, n: int) -> Node3D:
	var l: Node3D = Layer.new()
	add_child(l)
	await get_tree().process_frame
	l._enabled = true
	l._on_http_completed(OK_RESULT, 200, PackedStringArray(), LayerTests.snapshot_json(sid, n).to_utf8_buffer())
	return l


func _run_route(layer: Node3D, seconds: float) -> void:
	for i in int(seconds / 0.1):
		layer._route.tick(0.1, 1.2, -1.0, 0.0, true)


func _auth(url: String, method: String, _body: String) -> PackedStringArray:
	return PackedStringArray(["Authorization: Nostr test %s %s" % [method, url], "Content-Type: application/json"])


func _search(layer: Node3D, hud: Node3D) -> RecordingSearch:
	var s := RecordingSearch.new()
	s.recent_path = "user://test_memory_search_recent_%d.json" % randi()
	add_child(s)
	s.setup("http://backend:4000", Callable(self, "_auth"), layer, hud)
	return s


# --- presets -----------------------------------------------------------------

func test_presets_are_curated_plus_one_per_snapshot_namespace() -> void:
	assert_true(ClassDB.class_exists("MemoryQuery"), "gdext library loaded")
	var layer: Node3D = await _make_layer("snap-7f3a", 40)
	var s := _search(layer, null)
	var labels: Array = s.presets().map(func(p: Dictionary) -> String: return str(p["label"]))
	assert_true(labels.has("recent architecture decisions (in project-state)"), "curated, scoped to a loaded namespace: %s" % str(labels))
	assert_true(labels.has("agent coordination and swarms"), "curated, global without its namespace")
	for ns in ["dream-cycle", "patterns", "project-state"]:
		assert_true(labels.has("what does %s hold" % ns), "a question per namespace (%s)" % ns)
	var ns_preset: Dictionary = s.presets().filter(func(p: Dictionary) -> bool: return str(p["text"]) == "what does patterns hold")[0]
	assert_eq(str(ns_preset["namespace"]), "patterns", "searched within that namespace")
	s.queue_free()
	layer.queue_free()


func test_a_preset_posts_the_signed_query_and_becomes_recent() -> void:
	var layer: Node3D = await _make_layer("snap-7f3a", 40)
	var s := _search(layer, null)
	var i: int = s.presets().map(func(p: Dictionary) -> String: return str(p["text"])).find("what does patterns hold")
	assert_true(s.run_preset(i), "dispatched")
	assert_eq(s.posts.size(), 1)
	assert_eq(str(s.posts[0]["url"]), "http://backend:4000/api/memory-cloud/query", "the desktop explorer's endpoint")
	var body: Dictionary = JSON.parse_string(str(s.posts[0]["body"]))
	assert_eq(body, {"text": "what does patterns hold", "k": 50.0, "namespace": "patterns"}, "k = the server ceiling, the HUD lists 8")
	assert_true(str((s.posts[0]["headers"] as PackedStringArray)[0]).begins_with("Authorization: Nostr test POST http://backend:4000/api/memory-cloud/query"),
		"signed for the exact POST URL (ADR-2076, Invariant 6)")
	assert_false(s.run_preset(0), "one query in flight at a time")
	assert_eq(s.posts.size(), 1)
	s.on_query_completed(OK_RESULT, 200, PackedStringArray(), _fixture_text().to_utf8_buffer())
	assert_eq(str(s.presets()[0]["text"]), "what does patterns hold", "the query is now the first preset")
	# persisted: a fresh search object on the same file sees it
	var again := _search(layer, null)
	again.recent_path = s.recent_path
	again._load_recent()
	assert_eq(str(again.presets()[0]["text"]), "what does patterns hold", "recent queries survive a relaunch")
	DirAccess.remove_absolute(s.recent_path)
	again.queue_free()
	s.queue_free()
	layer.queue_free()


# --- response → HUD list + route ----------------------------------------------

func test_hits_list_and_sidecar_route_from_the_response() -> void:
	var hud: Node3D = await _make_hud()
	var layer: Node3D = await _make_layer("snap-7f3a", 40)
	var s := _search(layer, hud)
	s.run_preset(0)
	s.on_query_completed(OK_RESULT, 200, PackedStringArray(), _fixture_text().to_utf8_buffer())
	# the HUD list
	var rows: Array = hud.find_pages.memory_hits
	assert_eq(rows.size(), 6, "one row per hit (≤ 8)")
	assert_eq((rows[0] as Button).text, "1. adr-2135-separated-layout · project-state · 0.81 ●")
	assert_eq((rows[1] as Button).text, "2. xr-hud-532px-host · patterns · 0.77 ☐", "unsampled hit, drawn from its own position")
	assert_true(hud.find_pages.memory_status.text.contains("4 of 6 in the sample"), hud.find_pages.memory_status.text)
	assert_true(hud.find_pages.memory_status.text.contains("query point → sidecar top-k (5 drawn, 4 in sample"), "honest about what the route is")
	assert_true(hud.find_pages.memory_status.text.contains("not a search path"))
	# the route: real gate, real geometry, from the query point (ADR-2136)
	assert_true(layer.route_active(), "route drawn")
	assert_eq(layer.route_source(), "sidecar_top_k")
	assert_eq(int(layer._route.hop_count()), 5, "query point + five placed hits (one outside the sample), five hops")
	assert_gt(layer.cue_alpha(), -0.001)
	assert_eq(layer.agreement_line(), "Route: query point → sidecar top-k (5 drawn, 4 in sample)",
		"the Memory row line works without a desktop relay")
	s.queue_free()
	layer.queue_free()
	hud.queue_free()
	await get_tree().process_frame


func test_pressing_a_hit_sends_the_guide_cue_there() -> void:
	var hud: Node3D = await _make_hud()
	var layer: Node3D = await _make_layer("snap-7f3a", 40)
	var s := _search(layer, hud)
	s.run_preset(0)
	s.on_query_completed(OK_RESULT, 200, PackedStringArray(), _fixture_text().to_utf8_buffer())
	_run_route(layer, 6.0)   # let the first cue finish (tick clamps dt to 0.1 s)
	assert_eq(layer.cue_alpha(), 0.0, "first cue over")
	assert_true(s.focus_hit(2), "sampled hit (row 4)")
	layer._route.tick(0.5, 1.2, -1.0, 0.0, true)
	assert_gt(layer.cue_alpha(), 0.0, "the cue replays towards the picked point")
	_run_route(layer, 6.0)
	assert_true(s.focus_hit(1), "an unsampled hit is guided to where its own embedding lands")
	layer._route.tick(0.5, 1.2, -1.0, 0.0, true)
	assert_gt(layer.cue_alpha(), 0.0)
	assert_false(s.focus_hit(5), "a hit the server could not place has no point")
	assert_true(hud._notice_active(), "and the HUD says so")
	assert_false(s.focus_hit(99), "out of range")
	s.queue_free()
	layer.queue_free()
	hud.queue_free()
	await get_tree().process_frame


func test_a_query_for_another_snapshot_reloads_the_cloud_first() -> void:
	var layer: Node3D = await _make_layer("old-snap", 40)
	layer._enabled = false   # cloud hidden: the route waits for the next load (no fetch from an empty base)
	var s := _search(layer, null)
	s.on_query_completed(OK_RESULT, 200, PackedStringArray(), _fixture_text().to_utf8_buffer())
	assert_false(layer.route_active(), "held until the cloud matches")
	assert_true(layer._route.has_pending())
	layer._on_http_completed(OK_RESULT, 200, PackedStringArray(), LayerTests.snapshot_json("snap-7f3a", 40).to_utf8_buffer())
	assert_true(layer.route_active(), "drawn once the snapshot it names is loaded")
	s.queue_free()
	layer.queue_free()


func test_failures_are_explained_and_release_the_gate() -> void:
	var hud: Node3D = await _make_hud()
	var layer: Node3D = await _make_layer("snap-7f3a", 40)
	var s := _search(layer, hud)
	for c in [[401, "not searched (http 401)"], [403, "not searched (http 403)"], [429, "budget"], [503, "unavailable"], [400, "rejected"]]:
		assert_true(s.run_preset(0), "gate open for %d" % c[0])
		s.on_query_completed(OK_RESULT, int(c[0]), PackedStringArray(), "{\"error\":\"nope\"}".to_utf8_buffer())
		assert_true(hud.find_pages.memory_status.text.to_lower().contains(str(c[1])), "%d: %s" % [c[0], hud.find_pages.memory_status.text])
	assert_true(s.run_preset(0))
	s.on_query_completed(OK_RESULT, 401, PackedStringArray(), PackedByteArray())
	assert_string_contains(hud._notice_text, "did not accept this headset's signature")
	assert_true(s.run_preset(0))
	s.on_query_completed(OK_RESULT, 403, PackedStringArray(), PackedByteArray())
	assert_string_contains(hud._notice_text, "Admin or Owner")
	s._auth = func(_url: String, _method: String, _body: String) -> PackedStringArray: return ["Authorization: Bearer dev"]
	assert_true(s.run_preset(0))
	s.on_query_completed(OK_RESULT, 401, PackedStringArray(), PackedByteArray())
	assert_string_contains(hud._notice_text, "no key of its own")
	assert_true(s.run_preset(0))
	s.on_query_completed(HTTPRequest.RESULT_CANT_CONNECT, 0, PackedStringArray(), PackedByteArray())
	assert_true(hud.find_pages.memory_status.text.to_lower().contains("unreachable"))
	assert_true(s.run_preset(0))
	s.on_query_completed(OK_RESULT, 200, PackedStringArray(), "{not json".to_utf8_buffer())
	assert_true(hud.find_pages.memory_status.text.to_lower().contains("could not be read"))
	assert_false(layer.route_active(), "no route from a failure")
	s.queue_free()
	layer.queue_free()
	hud.queue_free()
	await get_tree().process_frame


# --- the page -----------------------------------------------------------

func test_the_memory_page_holds_full_lists_inside_532px() -> void:
	var hud: Node3D = await _make_hud()
	hud.show_page("memory")
	var page: Control = hud.get_node("%s/MemoryPage" % TABS)
	# fill both lists past what they show at once
	var labels: Array = []
	for i in 14:
		labels.append("preset %d with a fairly long label to wrap the grid" % i)
	hud.set_memory_presets(labels)
	var hits: Array = []
	for i in 8:
		hits.append({"line": "%d. some-key · patterns · 0.80 ●" % (i + 1), "row": i})
	hud.set_memory_hits("8 hits · hnsw 9 ms · 8 of 8 in the sample · route: sidecar top-k in rank order (not a search path)", hits)
	await get_tree().process_frame
	await get_tree().process_frame
	assert_lte(page.get_combined_minimum_size().y, 532.0, "it fits with full lists (Invariant 5)")
	var host: Control = hud.get_node(TABS)
	assert_lte(page.get_combined_minimum_size().y, host.size.y + 1.0)
	watch_signals(hud)
	for b: Button in hud.find_pages.memory_presets + hud.find_pages.memory_hits:
		assert_eq(b.action_mode, BaseButton.ACTION_MODE_BUTTON_PRESS, "press-fire: %s" % b.text)
		assert_true(b.has_meta(hud.HINT_META), "hint: %s" % b.text)
	(hud.find_pages.memory_presets[3] as Button).pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["memory_preset:3"])
	(hud.find_pages.memory_hits[5] as Button).pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["memory_hit:5"])
	hud.queue_free()
	await get_tree().process_frame


# --- typed queries: the on-screen keyboard (ADR-2136) ---------------------------

func test_the_keyboard_opens_in_place_types_and_submits_inside_532px() -> void:
	var hud: Node3D = await _make_hud()
	hud.show_page("memory")
	var page: Control = hud.get_node("%s/MemoryPage" % TABS)
	assert_true(page.is_ancestor_of(hud.find_pages.memory_type))
	assert_eq(hud.find_pages.memory_type.action_mode, BaseButton.ACTION_MODE_BUTTON_PRESS, "press-fire (Invariant 4)")
	assert_false(hud.find_pages.memory_keyboard.visible, "closed until asked")
	hud.find_pages.memory_type.pressed.emit()
	await get_tree().process_frame
	await get_tree().process_frame
	assert_true(hud.find_pages.memory_keyboard.visible, "the keyboard opens")
	assert_false(hud.find_pages._memory_box.visible, "in place of the lists")
	assert_lte(page.get_combined_minimum_size().y, 532.0, "keyboard page fits (Invariant 5)")
	var keys: Dictionary = hud.find_pages.memory_keyboard.keys
	# QWERTY, digits, space, backspace, enter; every key press-fire with a hint
	for k in ["q", "w", "e", "r", "t", "y", "a", "z", "m", "1", "0", "-", "space", "backspace", "enter", "cancel", "scope"]:
		var b: Button = keys[k] if k != "scope" else hud.find_pages.scope_key
		assert_not_null(b, "key %s" % k)
		assert_eq(b.action_mode, BaseButton.ACTION_MODE_BUTTON_PRESS, "press-fire: %s" % k)
		assert_true(b.has_meta(hud.HINT_META), "hint: %s" % k)
		assert_gte(b.size.x, 56.0, "wand-sized key: %s (%.0f px)" % [k, b.size.x])
	watch_signals(hud)
	for k in ["h", "u", "d", "space", "x", "backspace", "l", "a", "y", "o", "u", "t"]:
		(hud.find_pages.memory_keyboard.keys[k] as Button).pressed.emit()
	assert_string_contains(hud.find_pages.memory_keyboard.entry.text, "hud layout")
	(hud.find_pages.memory_keyboard.keys["enter"] as Button).pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["memory_typed:|hud layout"])  # no scopes set: all of memory
	assert_false(hud.find_pages.memory_keyboard.visible, "closes on search")
	assert_true(hud.find_pages._memory_box.visible, "back to the results")
	# cancel closes without searching
	hud.find_pages.open_memory_keyboard()
	(hud.find_pages.memory_keyboard.keys["q"] as Button).pressed.emit()
	(hud.find_pages.memory_keyboard.keys["cancel"] as Button).pressed.emit()
	assert_false(hud.find_pages.memory_keyboard.visible)
	assert_eq(get_signal_emit_count(hud, "control_pressed"), 1, "cancel sends nothing")
	# leaving the page closes it too
	hud.find_pages.open_memory_keyboard()
	hud.show_page("query")
	assert_false(hud.find_pages.memory_keyboard.visible)
	hud.queue_free()
	await get_tree().process_frame


func test_the_scope_key_cycles_namespaces_and_scopes_the_typed_query() -> void:
	# A global top-50 lands in the thinly sampled reference corpus, so a typed
	# query defaults to an estate namespace the cloud samples well (measured
	# live 2026-10-08: global 0 of 50 in the sample, patterns 14 of 50).
	var hud: Node3D = await _make_hud()
	hud.set_memory_scopes(["", "project-state", "patterns"], 1)
	hud.find_pages.open_memory_keyboard()
	var scope: Button = hud.find_pages.scope_key
	assert_eq(scope.text, "In: project-state", "the default scope is shown")
	scope.pressed.emit()
	assert_eq(scope.text, "In: patterns")
	scope.pressed.emit()
	assert_eq(scope.text, "In: all memory", "wraps to all")
	scope.pressed.emit()
	assert_eq(scope.text, "In: project-state")
	watch_signals(hud)
	for k in ["b", "u", "g", "s"]:
		(hud.find_pages.memory_keyboard.keys[k] as Button).pressed.emit()
	(hud.find_pages.memory_keyboard.keys["enter"] as Button).pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["memory_typed:project-state|bugs"])
	hud.queue_free()
	await get_tree().process_frame


func test_the_search_offers_scopes_with_project_state_first_choice() -> void:
	var hud: Node3D = await _make_hud()
	var layer: Node3D = await _make_layer("snap-7f3a", 40)
	var s := _search(layer, hud)
	var scopes: Array = s.scopes()
	assert_eq(str(scopes[0]), "", "all of memory is always offered")
	assert_eq(scopes.slice(1, 3), ["project-state", "patterns"], "estate namespaces first: %s" % str(scopes))
	assert_true(scopes.has("dream-cycle"), "then the most-sampled others")
	assert_lte(scopes.size(), 1 + s.SCOPE_NAMESPACES)
	assert_eq(str(hud.find_pages.scopes[hud.find_pages.scope_index]), "project-state", "default scope")
	s.queue_free()
	layer.queue_free()
	hud.queue_free()
	await get_tree().process_frame


func test_a_typed_query_posts_globally_and_becomes_recent() -> void:
	var layer: Node3D = await _make_layer("snap-7f3a", 40)
	var s := _search(layer, null)
	assert_false(s.run_text("   "), "blank is not sent")
	assert_true(s.handle_control("memory_typed:|how does the headset lay out the graphs"))
	assert_eq(s.posts.size(), 1)
	var body: Dictionary = JSON.parse_string(str(s.posts[0]["body"]))
	assert_eq(body, {"text": "how does the headset lay out the graphs", "k": 50.0}, "empty scope: searched globally")
	s.on_query_completed(OK_RESULT, 200, PackedStringArray(), _fixture_text().to_utf8_buffer())
	assert_eq(str(s.presets()[0]["text"]), "how does the headset lay out the graphs", "typed query is now a preset")
	assert_true(layer.route_active(), "drawn from the query point")
	DirAccess.remove_absolute(s.recent_path)
	s.queue_free()
	layer.queue_free()


# Every headset route source plays the walk: a preset, the same preset again
# (an operator action, not the desktop's repeat), and a typed query.
func test_presets_and_typed_queries_always_play_the_walk() -> void:
	var layer: Node3D = await _make_layer("snap-7f3a", 40)
	layer.reduced_motion = false
	var s := _search(layer, null)
	var mat: ShaderMaterial = (layer.get_node("CloudRoot/CloudCore/Route/Tube") as MeshInstance3D).material_override
	for step in ["preset", "same preset", "typed"]:
		if step == "typed":
			assert_true(s.handle_control("memory_typed:|how does the headset lay out the graphs"))
		else:
			assert_true(s.run_preset(0))
		s.on_query_completed(OK_RESULT, 200, PackedStringArray(), _fixture_text().to_utf8_buffer())
		assert_true(layer.route_active(), step)
		for i in 45:
			layer._process(1.0 / 90.0)
		var head: float = float(mat.get_shader_parameter("head_u"))
		assert_lt(head, 0.9, "%s: walking, not fully drawn (head_u %.2f)" % [step, head])
		assert_almost_eq(float(mat.get_shader_parameter("walk")), 1.0, 1e-4, step)
		assert_true(bool(layer.comet_view()["shown"]), "%s: comet shown" % step)
		# let it converge before the next query
		for i in 450:
			layer._process(1.0 / 90.0)
		assert_almost_eq(float(mat.get_shader_parameter("head_u")), 1.0, 1e-4, step)
	DirAccess.remove_absolute(s.recent_path)
	s.queue_free()
	layer.queue_free()


func test_scene_routes_typed_queries_to_the_search() -> void:
	var gs: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	var layer: Node3D = await _make_layer("snap-7f3a", 40)
	var s := _search(layer, null)
	gs._memory_search = s
	gs._on_hud_control("memory_typed:patterns|open bugs")
	assert_eq(s.posts.size(), 1, "a typed query runs")
	var body: Dictionary = JSON.parse_string(str(s.posts[0]["body"]))
	assert_eq(body["text"], "open bugs")
	assert_eq(body["namespace"], "patterns", "within the chosen scope")
	gs.free()
	s.queue_free()
	layer.queue_free()


func test_scene_routes_memory_intents_to_the_search() -> void:
	var gs: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	var layer: Node3D = await _make_layer("snap-7f3a", 40)
	var s := _search(layer, null)
	gs._memory_search = s
	gs._on_hud_control("memory_preset:0")
	assert_eq(s.posts.size(), 1, "a preset press runs the query")
	s.on_query_completed(OK_RESULT, 200, PackedStringArray(), _fixture_text().to_utf8_buffer())
	_run_route(layer, 6.0)
	gs._on_hud_control("memory_hit:0")
	layer._route.tick(0.2, 1.2, -1.0, 0.0, true)
	assert_gt(layer.cue_alpha(), 0.0, "a hit press cues its point")
	gs.free()
	s.queue_free()
	layer.queue_free()
