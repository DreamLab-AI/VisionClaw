extends "res://addons/gut/test.gd"
const BackendCaps := preload("res://scripts/backend_caps.gd")

# WP1 domain colour toggle, WP2 settings/filter sync, WP4 cluster hulls.
# The data path goes through the real gdext BinaryProtocolClient (ingest_text /
# ingest = the socket's own classify → poll and frame-decode doors), so these
# need the native library built for this host (see xr-client/README.md).

const ParityScript := preload("res://scripts/graph_parity.gd")
const PhysicsFields := preload("res://scripts/physics_fields.gd")
const TABS := "HudViewport/HudControl/Root/Tabs"


# Stands in for GraphScene: exactly the members graph_parity.gd reads/writes.
class StubScene:
	extends Node
	var _selection_dirty: bool = false
	var _physics_pending: bool = false
	var _repel_k: float = 120.0
	var _rest_length: float = 50.0
	var _scaling_ratio: float = 0.1
	var _lin_log: bool = true
	var _center_gravity_k: float = NAN
	var _layout_mode_idx: int = 0
	var _dag_bias_on: bool = false
	var _dag_level_distance: float = 60.0
	var _plane_bias_k: float = 0.0
	var _plane_spacing: float = 60.0
	var _physics_state_text: String = ""
	var put_bodies: Array = []
	var put_accepts: bool = true
	var demo_posts: Array = []
	var demo_accepts: bool = true
	var _z_compression: float = 1.0
	var refreshed: int = 0
	func _refresh_controls_status() -> void:
		refreshed += 1
	func _put_physics_body(body: Dictionary) -> bool:
		put_bodies.append(body)
		return put_accepts
	func _post_demo(running: bool) -> bool:
		demo_posts.append(running)
		return demo_accepts
	func _http_base() -> String:
		return "http://127.0.0.1:9"
	func _auth_headers(_url: String, _method: String, _body: String) -> PackedStringArray:
		return PackedStringArray()


class StubHud:
	extends Node
	var forces: Array = []
	var demo_states: Array = []
	func set_demo_active(active: bool) -> void:
		demo_states.append(active)
	func render_forces(group: String, index: int, total: int, enabled: Variant, rows: Array) -> void:
		forces.append({"group": group, "index": index, "total": total, "enabled": enabled, "rows": rows})
	var modes: Array = []
	var notices: Array = []
	func set_visual_modes(color_mode: int, hull_source: int, hull_count: int = -1) -> void:
		modes.append([color_mode, hull_source, hull_count])
	func flash_notice(text: String, _seconds: float = 8.0) -> void:
		notices.append(text)


func _client() -> RefCounted:
	assert_true(ClassDB.class_exists("BinaryProtocolClient"), "gdext library loaded")
	return BinaryProtocolClient.create()


# V3 frame: [0x03] + 52-byte records (id, pos×3, vel×3, sssp, parent, cluster,
# anomaly, community, centrality), little-endian — binary_protocol.rs layout.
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
		b.put_u32(int(n.get("cluster", 0)))
		b.put_float(0.0)
		b.put_u32(int(n.get("community", 0)))
		b.put_float(0.5)
	return b.data_array


func _drawn(client: RefCounted, ids: Array) -> int:
	var buf: PackedFloat32Array = client.build_node_buffer(PackedInt32Array(ids), 1.0, 0.7, 1.9)
	return buf.size() / 20


func _seed_graph(client: RefCounted) -> void:
	client.ingest_text(JSON.stringify({
		"type": "initialGraphLoad",
		"nodes": [
			{"id": 1, "label": "Good", "metadata": {"quality_score": "0.9", "source_domain": "robotics"}},
			{"id": 2, "label": "Weak", "metadata": {"quality_score": "0.1"}},
			{"id": 3, "label": "Stub", "metadata": {"type": "linked_page", "quality_score": "0.95"}},
		],
		"edges": [{"id": "e", "source_id": 1, "target_id": 2}],
		"timestamp": 1,
	}))
	client.ingest(_v3([
		{"id": 1, "pos": Vector3(0, 0, 0)},
		{"id": 2, "pos": Vector3(10, 0, 0)},
		{"id": 3, "pos": Vector3(0, 10, 0)},
	]))


func _parity_with(client: RefCounted) -> Array:
	var scene := StubScene.new()
	var hud := StubHud.new()
	var root := Node3D.new()
	add_child_autofree(scene)
	add_child_autofree(hud)
	add_child_autofree(root)
	var parity: Node = ParityScript.new()
	add_child_autofree(parity)
	parity.setup(scene, client, root, hud)
	return [parity, scene, hud, root]


# --- WP2 ---------------------------------------------------------------------

func test_node_filter_frame_changes_the_visible_node_count() -> void:
	var client := _client()
	_seed_graph(client)
	assert_eq(_drawn(client, [1, 2, 3]), 3, "no filter received → all three drawn")
	var p: Array = _parity_with(client)
	var parity: Node = p[0]
	var consumed: bool = parity.route_text(JSON.stringify({
		"type": "settingsUpdated", "category": "nodeFilter", "updatedBy": "peer",
		"timestamp": 10,
		"settings": {"enabled": true, "qualityThreshold": 0.5, "filterByQuality": true,
			"filterByAuthority": false, "filterMode": "and", "includeLinkedPages": false},
	}), "settingsUpdated")
	assert_true(consumed)
	assert_eq(str(parity.last_event.get("kind")), "node_filter")
	assert_true(p[1]._selection_dirty, "draw domain marked for rebuild")
	# ADR-2188 D4: the filter greys out (highlight level 0) instead of removing.
	assert_eq(_drawn(client, [1, 2, 3]), 3, "filtered nodes stay drawn")
	assert_eq(int(client.highlight_level_of(2)), 0, "low quality node greyed")
	assert_eq(int(client.highlight_level_of(3)), 0, "linked_page node greyed")
	assert_eq(int(client.highlight_level_of(1)), 1, "passing node normal")
	assert_eq(int(client.filter_hidden_count()), 2)
	assert_eq(p[2].notices.size(), 1, "operator told why the view changed")


func test_stale_and_own_echo_frames_change_nothing() -> void:
	var client := _client()
	_seed_graph(client)
	client.set_own_pubkey("abcd")
	var parity: Node = _parity_with(client)[0]
	var f := {"type": "settingsUpdated", "category": "nodeFilter", "updatedBy": "peer", "timestamp": 50,
		"settings": {"enabled": false, "includeLinkedPages": true}}
	parity.route_text(JSON.stringify(f), "settingsUpdated")
	assert_eq(_drawn(client, [1, 2, 3]), 3)
	f["timestamp"] = 40
	f["settings"] = {"enabled": true, "filterMode": "and", "qualityThreshold": 0.99}
	parity.route_text(JSON.stringify(f), "settingsUpdated")
	assert_eq(str(parity.last_event.get("reason")), "stale")
	assert_eq(_drawn(client, [1, 2, 3]), 3, "older frame ignored")
	f["timestamp"] = 60
	f["updatedBy"] = "ABCD"
	parity.route_text(JSON.stringify(f), "settingsUpdated")
	assert_eq(str(parity.last_event.get("reason")), "own_echo")
	assert_eq(_drawn(client, [1, 2, 3]), 3, "own echo ignored")


func test_unhandled_types_fall_through_to_graph_scene() -> void:
	var parity: Node = _parity_with(_client())[0]
	assert_false(parity.route_text("{\"type\":\"nodeUnpinAck\"}", "nodeUnpinAck"))
	assert_false(parity.route_text("{\"type\":\"broker:new_case\"}", "broker:new_case"))


func test_physics_category_queues_a_read_and_the_body_syncs_hud_state() -> void:
	var client := _client()
	var p: Array = _parity_with(client)
	var parity: Node = p[0]
	var scene: StubScene = p[1]
	parity.route_text(JSON.stringify({"type": "settingsUpdated", "category": "physics",
		"updatedBy": "peer", "timestamp": 5}), "settingsUpdated")
	assert_eq(str(parity.last_event.get("kind")), "refetch")
	# A local write in flight defers the read (never races the staged commit).
	scene._physics_pending = true
	parity._maybe_fetch_physics()
	assert_eq(parity.physics_refetches, 0)
	scene._physics_pending = false
	parity._maybe_fetch_physics()
	assert_eq(parity.physics_refetches, 1, "GET dispatched once the gate clears")
	# The response body maps onto the tracked HUD state; nothing is written back.
	var view: Dictionary = parity.apply_physics_body(
		"{\"layoutMode\":\"radial\",\"linLogMode\":false,\"scalingRatio\":0.4,\"repelK\":320.0,\"centerGravityK\":0.13,\"restLength\":70.0,\"dagBiasK\":0.6,\"dagLevelDistance\":100.0,\"axisCompressionZ\":0.3,\"graphSeparationX\":250.0}")
	assert_false(scene._lin_log)
	assert_eq(PhysicsFields.layout_modes()[scene._layout_mode_idx], "radial", "the button starts from the server's mode")
	assert_almost_eq(scene._scaling_ratio, 0.4, 0.001)
	assert_almost_eq(scene._center_gravity_k, 0.13, 1e-9)
	assert_eq(view.size(), 7, "a retired graphSeparationX is ignored (ADR-2135, 2026-10-08)")
	assert_almost_eq(scene._repel_k, 320.0, 0.001)
	assert_almost_eq(scene._rest_length, 70.0, 0.001)
	assert_true(scene._dag_bias_on)
	assert_almost_eq(scene._dag_level_distance, 100.0, 0.001)
	assert_almost_eq(scene._z_compression, 0.3, 0.001)
	assert_false("_graph_separation" in scene, "no separation state to write")
	assert_almost_eq(scene._plane_spacing, 60.0, 0.001, "absent field untouched")
	assert_gt(scene.refreshed, 0, "status line refreshed")


# --- WP1 ---------------------------------------------------------------------

func test_colour_toggle_flips_the_mode_and_the_node_colour() -> void:
	var client := _client()
	_seed_graph(client)
	var p: Array = _parity_with(client)
	var parity: Node = p[0]
	assert_eq(int(client.get_color_mode()), 0, "domain is the default")
	var dom: PackedFloat32Array = client.build_node_buffer(PackedInt32Array([1]), 1.0, 0.7, 1.9)
	# robotics #FFB74D (node 1 has degree 1 → slight lift, red stays ~1.0).
	assert_almost_eq(dom[12], 1.0, 0.02)
	assert_true(parity.handle_control("color_mode_toggle"))
	assert_eq(int(client.get_color_mode()), 1)
	var com: PackedFloat32Array = client.build_node_buffer(PackedInt32Array([1]), 1.0, 0.7, 1.9)
	assert_ne(Color(dom[12], dom[13], dom[14]), Color(com[12], com[13], com[14]), "colour changed")
	assert_eq(p[2].modes.back()[0], 1, "HUD face updated")


func test_colour_toggle_cycles_through_codescape_and_back() -> void:
	var client := _client()
	_seed_graph(client)
	var p: Array = _parity_with(client)
	var parity: Node = p[0]
	assert_true(parity.handle_control("color_mode_toggle"))
	assert_true(parity.handle_control("color_mode_toggle"))
	assert_eq(int(client.get_color_mode()), 2, "second press reaches the Codescape palette")
	assert_eq(p[2].modes.back()[0], 2, "HUD face shows the Codescape mode")
	assert_true(parity.handle_control("color_mode_toggle"))
	assert_eq(int(client.get_color_mode()), 0, "third press wraps to domain")


func test_backend_palette_defaults_codescape_to_its_community_palette() -> void:
	var client := _client()
	_seed_graph(client)
	var p: Array = _parity_with(client)
	var parity: Node = p[0]
	parity.apply_backend_palette("codescape")
	assert_eq(int(client.get_color_mode()), 2, "Codescape backend selects mode 2")
	assert_eq(p[2].modes.back()[0], 2, "HUD face follows")
	# Codescape nodes carry no corpus domain: the swatch must come from the wire
	# community, so two nodes in the same community share it exactly.
	client.ingest(_v3([
		{"id": 1, "pos": Vector3(0, 0, 0), "community": 44},
		{"id": 2, "pos": Vector3(10, 0, 0), "community": 44},
	]))
	var buf: PackedFloat32Array = client.build_node_buffer(PackedInt32Array([1, 2]), 1.0, 0.7, 1.9)
	assert_almost_eq(buf[12], buf[20 + 12], 0.0001, "same community, same red")
	assert_almost_eq(buf[13], buf[20 + 13], 0.0001, "same community, same green")
	parity.apply_backend_palette("visionclaw")
	assert_eq(int(client.get_color_mode()), 0, "VisionClaw backend restores the domain palette")


func test_backend_switch_drops_polls_and_rereads_physics() -> void:
	var client := _client()
	_seed_graph(client)
	var p: Array = _parity_with(client)
	var parity: Node = p[0]
	parity._demo_inflight = true
	parity._physics_inflight = true
	parity._settle_inflight = true
	parity._physics_wanted = false
	parity.on_backend_switched()
	assert_false(parity._demo_inflight, "demo poll abandoned")
	assert_false(parity._physics_inflight, "physics read abandoned")
	assert_false(parity._settle_inflight, "settlement read abandoned")
	assert_true(parity._physics_wanted, "physics re-read from the new backend")


func test_hud_colour_and_hull_buttons_fire_on_press_and_fit() -> void:
	var hud: Node3D = load("res://scenes/HUD.tscn").instantiate()
	add_child_autofree(hud)
	await get_tree().process_frame
	await get_tree().process_frame
	var colour := _find_button(hud.get_node("%s/ColoursPage" % TABS), "Colour nodes by")
	var hulls := _find_button(hud.get_node("%s/ColoursPage" % TABS), "Cluster hulls")
	assert_not_null(colour)
	assert_not_null(hulls)
	assert_eq(colour.action_mode, BaseButton.ACTION_MODE_BUTTON_PRESS, "Invariant 4")
	assert_eq(hulls.action_mode, BaseButton.ACTION_MODE_BUTTON_PRESS, "Invariant 4")
	watch_signals(hud)
	colour.pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["color_mode_toggle"])
	hulls.pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["hulls_cycle"])
	hud.set_visual_modes(1, 1, 7)
	assert_eq(colour.state_text(), "Community")
	assert_eq(hulls.state_text(), "☑ Clusters (7)")
	var host: Control = hud.get_node(TABS)
	for page_name in ["ColoursPage", "LegendPage"]:
		var need: float = (hud.get_node("%s/%s" % [TABS, page_name]) as Control).get_combined_minimum_size().y
		assert_lte(need, host.size.y + 1.0, "%s fits the page host (Invariant 5)" % page_name)


func test_key_page_lists_every_domain_swatch() -> void:
	var hud: Node3D = load("res://scenes/HUD.tscn").instantiate()
	add_child_autofree(hud)
	await get_tree().process_frame
	var keys: Array = []
	_collect_keys(hud.get_node("%s/LegendPage" % TABS), keys)
	for label in ["AI", "Blockchain", "Robotics", "Spatial", "Collab", "Infra", "Space", "Earth obs", "Other / none", "Cluster hulls"]:
		assert_has(keys, label, "Key row %s" % label)


# --- WP4 ---------------------------------------------------------------------

func test_hull_cycle_builds_one_surface_over_server_clusters() -> void:
	var client := _client()
	var nodes: Array = []
	for i in range(12):
		var a := float(i)
		nodes.append({"id": i + 1, "pos": Vector3(cos(a) * 50.0, sin(a * 1.3) * 50.0, a * 7.0),
			"cluster": 3 if i < 6 else 4})
	client.ingest(_v3(nodes))
	var ids: Array = []
	for i in range(12):
		ids.append(i + 1)
	_drawn(client, ids)
	var p: Array = _parity_with(client)
	var parity: Node = p[0]
	assert_true(parity.handle_control("hulls_cycle"))
	assert_eq(parity.hull_source, 1)
	parity._process(1.0)
	assert_eq(parity.hull_count, 2)
	var inst: MeshInstance3D = (p[3] as Node3D).get_node("ClusterHulls")
	assert_true(inst.visible)
	assert_eq(inst.mesh.get_surface_count(), 1, "all hulls in one surface → one draw call")
	assert_gt(parity.hull_triangles, 0)
	# Off clears the mesh.
	parity.handle_control("hulls_cycle")
	parity.handle_control("hulls_cycle")
	assert_eq(parity.hull_source, 0)
	assert_false(inst.visible)


func test_hull_mesh_from_points_at_the_cap_stays_in_budget() -> void:
	var client := _client()
	var pts := PackedVector3Array()
	var groups := PackedInt32Array()
	for c in range(40):
		for i in range(50):
			var a := float(i) * 2.399
			pts.append(Vector3(c * 80.0 + cos(a) * 20.0, float(i % 9) * 3.0, sin(a) * 20.0))
			groups.append(c + 1)
	var d: Dictionary = client.hull_mesh_from_points(pts, groups, 0.15, 1000)
	assert_eq(int(d["hulls"]), 32, "capped at 32")
	assert_lte(int(d["triangles"]), 32 * 124)
	var mesh: ArrayMesh = ParityScript.make_hull_mesh(d)
	assert_eq(mesh.get_surface_count(), 1)


func _find_button(root: Node, text: String) -> Button:
	for n in root.get_children():
		if n is Button and (n as Button).text == text:
			return n
		var found := _find_button(n, text)
		if found != null:
			return found
	return null


func _collect_keys(root: Node, out: Array) -> void:
	for n in root.get_children():
		if n.has_meta(&"key"):
			out.append(String(n.get_meta(&"key")))
		_collect_keys(n, out)

# GET /api/graph/settlement: the server's own settlement telemetry. A fallback (no GPU
# answer) or an unreachable endpoint must never read as a measurement.
func test_physics_state_text_is_honest_about_what_it_knows() -> void:
	var live := "{\"settlementState\":{\"isSettled\":false,\"stableFrameCount\":0,\"kineticEnergy\":0.207},\"telemetryLive\":true,\"physicsRunning\":true}"
	assert_eq(ParityScript.describe_physics_state(live), "settling KE 0.21")
	var settled := "{\"settlementState\":{\"isSettled\":true,\"stableFrameCount\":9,\"kineticEnergy\":0.0},\"telemetryLive\":true,\"physicsRunning\":true}"
	assert_eq(ParityScript.describe_physics_state(settled), "settled")
	var paused := "{\"settlementState\":{\"isSettled\":false,\"stableFrameCount\":0,\"kineticEnergy\":0.3},\"telemetryLive\":true,\"physicsRunning\":false}"
	assert_eq(ParityScript.describe_physics_state(paused), "paused")
	var fallback := "{\"settlementState\":{\"isSettled\":true,\"stableFrameCount\":0,\"kineticEnergy\":0.0},\"telemetryLive\":false,\"physicsRunning\":true}"
	assert_eq(ParityScript.describe_physics_state(fallback), "GPU not reporting")
	assert_eq(ParityScript.describe_physics_state("not json"), "unavailable")
	assert_eq(ParityScript.describe_physics_state("{}"), "unavailable")
	# An enveloped body is accepted too.
	assert_eq(ParityScript.describe_physics_state("{\"data\":" + settled + "}"), "settled")


func test_a_layout_that_stands_still_without_a_pause_says_why() -> void:
	var said := func(more: Dictionary) -> String:
		var body := {"settlementState": {"isSettled": true, "stableFrameCount": 0, "kineticEnergy": 0.0}, "telemetryLive": true, "physicsRunning": false}
		return ParityScript.describe_physics_state(JSON.stringify(body.merged(more, true)))
	assert_string_contains(said.call({"engineMissing": true, "engineFailed": false}), "no graphics engine")
	assert_string_contains(said.call({"engineMissing": false, "engineFailed": true}), "the graphics engine had errors")
	assert_string_contains(said.call({"engineMissing": false, "engineFailed": true, "physicsRunning": true}), "had errors")
	assert_eq(said.call({"engineMissing": false, "engineFailed": false}), "paused")
	assert_eq(said.call({}), "paused", "an older server gives neither")
	assert_eq(said.call({"switchedOff": true}), "paused")
	assert_string_contains(said.call({"switchedOff": false}), "at rest until something changes")
	assert_eq(said.call({"engineMissing": null, "engineFailed": "no"}), "paused")
	assert_eq(said.call({"telemetryLive": false, "engineMissing": true}), "GPU not reporting", "nobody answered for it")


func test_a_silent_source_is_said_in_the_desktops_words() -> void:
	var now: float = Time.get_unix_time_from_datetime_string("2026-12-25T12:00:00")
	var said := func(silent: Variant, bias: int = 0) -> String:
		return ParityScript.describe_silence(JSON.stringify({"success": true, "nodes": [], "sourceSilent": silent}), now, bias)
	var at := "2026-12-25T10:02:41.123456789Z"
	assert_eq(said.call({"lastAnswer": at, "everySource": true}), "Agents as of 10:02, source not answering")
	assert_eq(said.call({"lastAnswer": at, "everySource": false}), "One agent source not answering since 10:02")
	assert_eq(said.call({"lastAnswer": "2026-12-25T10:02:41Z", "everySource": true}, 90), "Agents as of 11:32, source not answering", "by the wearer's clock")
	assert_eq(said.call({"lastAnswer": "2026-12-01T00:00:00Z", "everySource": true}), "Agents as of 2026-12-01 00:00, source not answering")
	assert_eq(said.call({"lastAnswer": "2026-12-24T23:30:00Z", "everySource": true}, 60), "Agents as of 00:30, source not answering", "today is the wearer's day")
	assert_eq(said.call({"lastAnswer": "soon", "everySource": true}), "Agent source not answering")
	assert_eq(said.call({"lastAnswer": 5, "everySource": "yes"}), "One agent source not answering", "of a kind not known")
	assert_eq(said.call({"everySource": false}), "One agent source not answering")
	assert_eq(said.call(null), "")
	for older: String in ["{\"success\":true,\"nodes\":[]}", "", "not json", "[]"]:
		assert_eq(ParityScript.describe_silence(older, now, 0), "", older)
	assert_eq(ParityScript.describe_silence("{\"data\":{\"sourceSilent\":{\"everySource\":true}}}", now, 0), "Agent source not answering", "enveloped")


# Answers GET /api/bots/data in the production scene, and nothing else.
func test_the_silence_is_asked_for_only_while_the_agents_are_listed() -> void:
	var listener := TCPServer.new()
	assert_eq(listener.listen(0, "127.0.0.1"), OK)
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child_autofree(scene)
	await get_tree().process_frame
	scene.set_physics_process(false)
	var parity: Node = scene._parity
	parity.set_process(false)
	scene._vc_conn.close()
	scene._vc_conn.ws_base = "ws://127.0.0.1:%d" % listener.get_local_port()
	scene._vc_conn._connected = true
	scene.hud.visible = true
	var asked := []
	var answer := {"body": "{\"sourceSilent\":{\"everySource\":true}}", "code": 200}
	var peers := []
	var run := func(sec: float) -> void:
		parity._poll_roster(sec)
		for i: int in 40:
			await get_tree().process_frame
			OS.delay_msec(2)
			while listener.is_connection_available():
				peers.append(listener.take_connection())
			for p: StreamPeerTCP in peers.duplicate():
				p.poll()
				if p.get_available_bytes() > 0:
					asked.append(p.get_utf8_string(p.get_available_bytes()).get_slice(" ", 1))
					p.put_data(("HTTP/1.1 %d X\r\nContent-Length: %d\r\nConnection: close\r\n\r\n%s" % [answer["code"], answer["body"].length(), answer["body"]]).to_utf8_buffer())
					peers.erase(p)
	var notice: Label = scene.hud.agents_pages.notice
	scene.hud.show_page("layout")
	await run.call(60.0)
	assert_eq(asked, [], "the agents are not listed")
	scene.hud.show_page("agents")
	await run.call(0.1)
	assert_eq(asked, ["/api/bots/data"], "at once when they are")
	assert_eq(notice.text, "Agent source not answering")
	assert_true(notice.is_visible_in_tree())
	await run.call(5.0)
	assert_eq(asked.size(), 1, "and then every ten seconds")
	answer.merge({"code": 503, "body": "{\"error\":\"no roster\"}"}, true)
	await run.call(6.0)
	assert_eq(asked.size(), 2)
	assert_true(notice.visible, "a poll that failed is no news of the source")
	answer.merge({"code": 200, "body": "{\"sourceSilent\":null}"}, true)
	await run.call(11.0)
	assert_false(notice.visible, "it answers again")
	parity.apply_roster_body("{\"sourceSilent\":{\"everySource\":true}}")
	assert_true(notice.visible)
	scene._vc_conn._connected = false
	parity._process(0.01)
	assert_false(notice.visible, "without the server there are no agents to speak of")
	listener.stop()


func test_settlement_body_updates_the_hud_state() -> void:
	var p: Array = _parity_with(_client())
	var parity: Node = p[0]
	var scene: StubScene = p[1]
	parity.apply_settlement_body("{\"settlementState\":{\"isSettled\":false,\"stableFrameCount\":0,\"kineticEnergy\":1.5},\"telemetryLive\":true,\"physicsRunning\":true}")
	assert_eq(scene._physics_state_text, "settling KE 1.50")
	assert_gt(scene.refreshed, 0, "status line refreshed")


# ---- semantic forces (Forces tab): driven by the shared document, written through the physics PUT ----

func _forces_parity() -> Array:
	var p: Array = _parity_with(_client())
	return p


func test_forces_page_shows_the_first_force_without_inventing_values() -> void:
	var p: Array = _forces_parity()
	var parity: Node = p[0]
	var hud: StubHud = p[2]
	parity.handle_control("forces_next")
	parity.handle_control("forces_prev")
	var last: Dictionary = hud.forces.back()
	assert_eq(last["total"], 8)
	assert_eq(last["index"], 0)
	for r: Dictionary in last["rows"]:
		assert_eq(r["value"], "…", "nothing has been read from the server yet: no default is shown as if it were live")


func test_a_server_body_fills_the_page_and_stepping_puts_one_nested_field() -> void:
	var p: Array = _forces_parity()
	var parity: Node = p[0]
	var scene: StubScene = p[1]
	var hud: StubHud = p[2]
	parity.apply_physics_body('{"semantic":{"dag":{"verticalSpacing":100,"horizontalSpacing":50,"levelAttraction":0.03,"siblingRepulsion":0.05,"enabled":false}}}')
	var shown: Dictionary = hud.forces.back()
	assert_eq(shown["group"], "Levels")
	assert_eq(shown["enabled"], false)
	assert_eq(shown["rows"][2]["label"], "Levels: pull")
	assert_eq(shown["rows"][2]["idle"], "Levels", "off: the row says which switch makes it act")
	assert_eq(shown["rows"][2]["value"], "0.030")

	# "+" on the pull: one step of 0.005, sent as a nested single-field patch
	assert_true(parity.handle_control("forces_step:2:1"))
	assert_eq(scene.put_bodies.size(), 1)
	assert_eq(scene.put_bodies[0], {"semantic": {"dag": {"levelAttraction": 0.035}}})
	assert_eq(hud.forces.back()["rows"][2]["value"], "0.035", "the page shows the value just written")


func test_the_toggle_flips_enabled_only_and_a_refused_put_changes_nothing() -> void:
	var p: Array = _forces_parity()
	var parity: Node = p[0]
	var scene: StubScene = p[1]
	var hud: StubHud = p[2]
	parity.apply_physics_body('{"semantic":{"dag":{"levelAttraction":0.03,"enabled":false}}}')
	scene.put_accepts = false
	parity.handle_control("forces_toggle")
	assert_eq(scene.put_bodies.back(), {"semantic": {"dag": {"enabled": true}}})
	assert_eq(hud.forces.back()["enabled"], false, "the PUT could not start (one is in flight): the page does not claim a change")
	scene.put_accepts = true
	parity.handle_control("forces_toggle")
	assert_eq(hud.forces.back()["enabled"], true)
	assert_eq(hud.forces.back()["rows"][2]["idle"], "")


func test_stepping_a_value_not_yet_read_does_nothing() -> void:
	var p: Array = _forces_parity()
	var parity: Node = p[0]
	var scene: StubScene = p[1]
	parity.handle_control("forces_step:0:1")
	assert_eq(scene.put_bodies.size(), 0, "no value read from the server: nothing to step from")


func test_group_navigation_wraps_and_names_each_force() -> void:
	var p: Array = _forces_parity()
	var parity: Node = p[0]
	var hud: StubHud = p[2]
	var seen: Array = []
	for i in 8:
		parity.handle_control("forces_next")
		seen.append(hud.forces.back()["group"])
	assert_eq(seen.size(), 8)
	assert_eq(hud.forces.back()["group"], "Levels", "eight steps forward wrap to the first force")
	parity.handle_control("forces_prev")
	assert_eq(hud.forces.back()["index"], 7)


# ---- chase speed (shared with the desktop client) ----

const SceneScript := preload("res://scripts/graph_scene.gd")


func test_the_chase_ease_covers_63_percent_in_one_chase_time_at_any_frame_rate() -> void:
	for fps in [30.0, 45.0, 90.0, 120.0]:
		var dt: float = 1.0 / fps
		var remaining: float = 1.0
		var t: float = 0.0
		while t < SceneScript.CHASE_MS / 1000.0 - 1e-6:
			remaining *= 1.0 - SceneScript.chase_ease(dt)
			t += dt
		assert_almost_eq(1.0 - remaining, 0.632, 0.04, "63%% after one chase time at %d fps" % int(fps))


func test_a_longer_frame_eases_further_so_slow_frames_do_not_slow_the_motion() -> void:
	assert_gt(SceneScript.chase_ease(0.022), SceneScript.chase_ease(0.011))
	assert_lt(SceneScript.chase_ease(0.011), 1.0)


# ---- shared agents demo (ADR-2142): the server produces it, this client only controls it ----

const DEMO_IDS: Array = [0x8000D001, 0x8000D002, 0x8000D003, 0x8000D004, 0x8000D005, 0x8000D006]


# A 0x23 AGENT_ACTION batch with one event per demo agent, exactly as the server encodes it.
func _demo_frame(targets: Array) -> PackedByteArray:
	var out := PackedByteArray()
	out.resize(3)
	out.encode_u8(0, 0x23)
	out.encode_u16(1, DEMO_IDS.size())
	for i in DEMO_IDS.size():
		var body := PackedByteArray()
		body.resize(15)
		body.encode_u32(0, int(DEMO_IDS[i]) & 0xFFFFFFFF)
		body.encode_u32(4, int(targets[i % targets.size()]))
		body.encode_u8(8, 0)
		body.encode_u32(9, 1000 + i)
		body.encode_u16(13, 2000)
		var len_bytes := PackedByteArray()
		len_bytes.resize(2)
		len_bytes.encode_u16(0, body.size())
		out.append_array(len_bytes)
		out.append_array(body)
	return out


func test_demo_status_body_is_parsed_into_running_stopped_or_unavailable() -> void:
	assert_eq(ParityScript.parse_demo_status('{"running":true,"agentIds":[1,2]}'), 1)
	assert_eq(ParityScript.parse_demo_status('{"running":false,"agentIds":[]}'), 0)
	assert_eq(ParityScript.parse_demo_status('{"data":{"running":true,"agentIds":[]}}'), 1, "enveloped body")
	assert_eq(ParityScript.parse_demo_status(""), -1)
	assert_eq(ParityScript.parse_demo_status("not json"), -1)
	assert_eq(ParityScript.parse_demo_status('{"nope":1}'), -1)
	assert_eq(ParityScript.parse_demo_status('{"running":"yes"}'), -1, "a non-boolean is not a state")


func test_the_demo_button_asks_the_server_for_the_opposite_of_what_it_is_doing() -> void:
	var p: Array = _parity_with(_client())
	var parity: Node = p[0]
	var scene: StubScene = p[1]
	parity.apply_demo_body('{"running":false,"agentIds":[]}')
	assert_true(parity.handle_control("toggle_demo"))
	assert_eq(scene.demo_posts, [true], "stopped -> ask to start")
	parity.apply_demo_body('{"running":true,"agentIds":[1]}')
	assert_true(parity.handle_control("toggle_demo"))
	assert_eq(scene.demo_posts, [true, false], "running -> ask to stop")


func test_the_button_does_not_guess_before_the_server_has_answered() -> void:
	var p: Array = _parity_with(_client())
	var parity: Node = p[0]
	var scene: StubScene = p[1]
	assert_true(parity.handle_control("toggle_demo"))
	assert_eq(scene.demo_posts, [true], "unknown state is treated as stopped: the safe request is to start")
	scene.demo_accepts = false
	parity.handle_control("toggle_demo")
	assert_eq(parity.demo_running(), false, "a request that could not start changes nothing")


func test_the_hud_button_follows_the_server_state_not_the_local_click() -> void:
	var p: Array = _parity_with(_client())
	var parity: Node = p[0]
	var hud: StubHud = p[2]
	parity.apply_demo_body('{"running":true,"agentIds":[1]}')
	assert_eq(hud.demo_states.back(), true, "started from the desktop: this headset's button shows running")
	parity.apply_demo_body('{"running":false,"agentIds":[]}')
	assert_eq(hud.demo_states.back(), false)


func test_when_the_demo_stops_its_agents_leave_at_once_and_real_agents_stay() -> void:
	var c: RefCounted = _client()
	_seed_graph(c)
	var p: Array = _parity_with(c)
	var parity: Node = p[0]
	c.ingest(_demo_frame([1, 2]))
	assert_eq(c.agent_count(), 6, "the six server-sent demo agents are in the registry like any agent")
	# a real agent too
	var real := PackedByteArray()
	real.resize(3)
	real.encode_u8(0, 0x23)
	real.encode_u16(1, 1)
	var body := PackedByteArray()
	body.resize(15)
	body.encode_u32(0, 0x80000010)
	body.encode_u32(4, 1)
	body.encode_u32(9, 5000)
	body.encode_u16(13, 2000)
	var lb := PackedByteArray()
	lb.resize(2)
	lb.encode_u16(0, 15)
	real.append_array(lb)
	real.append_array(body)
	c.ingest(real)
	assert_eq(c.agent_count(), 7)
	parity.apply_demo_body('{"running":true,"agentIds":[1]}')
	parity.apply_demo_body('{"running":false,"agentIds":[]}')
	assert_eq(c.agent_count(), 1, "exactly the six reserved ids were retired")
	# The registry keys agents by their 26-bit node id (class and agent flag bits masked off).
	assert_true(c.agent_ids().has(0x10), "the real agent is untouched")


func test_demo_agents_are_named_for_their_roles_like_the_server_labels_them() -> void:
	var SceneScript := preload("res://scripts/graph_scene.gd")
	assert_eq(SceneScript.demo_role_name(0x8000D001), "Architect")
	assert_eq(SceneScript.demo_role_name(0xD003), "Coder", "class and agent flag bits are masked off")
	assert_eq(SceneScript.demo_role_name(0x8000D006), "Optimizer")
	assert_eq(SceneScript.demo_role_name(0x80000010), "", "a real agent has no synthetic name")


# --- hulls in the live scene --------------------------------------------------------------------

# The real scene with `clusters` of twelve nodes, and hulls switched on well after its start.
func _scene_with_clusters(clusters: int = 2) -> Node3D:
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(scene)
	await get_tree().process_frame
	scene.set_physics_process(false)
	for conn: Node in scene._conns.values():
		conn.close()
	scene._presence_client.close()
	var nodes: Array = []
	var frame := StreamPeerBuffer.new()
	frame.put_u8(3)
	for i: int in clusters * 12:
		nodes.append({"id": i + 1, "label": "N%d" % i, "node_type": "page", "metadata": {"type": "page"}})
		frame.put_u32((i + 1) | 0x40000000)
		for v: float in [float(i % 3) * 40.0, float(i / 3 % 2) * 40.0, float(i % 5) * 30.0 + 300.0 * float(i / 12), 0.0, 0.0, 0.0, 0.0]:
			frame.put_float(v)
		frame.put_32(-1)
		frame.put_u32(i / 12 + 1)
		frame.put_float(0.0)
		frame.put_u32(i / 12 + 1)
		frame.put_float(0.0)
	scene._vc_conn.client.ingest_text(JSON.stringify({"type": "initialGraphLoad", "nodes": nodes, "edges": []}))
	scene._vc_conn.client.ingest(frame.data_array)
	_run_scene(scene)
	assert_eq(scene._parity.hull_count, 0, "off")
	scene._parity.handle_control("hulls_cycle")
	return scene


# Three seconds and more. `others` is what the renderer counts beside the graph, in triangles.
func _run_scene(scene: Node3D, others: int = 0, steps: int = 14) -> void:
	for i: int in steps:
		scene._vc_conn._connected = true
		scene._budget._bucket_max = others
		scene._physics_process(0.25)
		scene._parity._process(0.25)


# Lets the crowd grow until there is room for one hull, and returns what `others` then is.
func _leave_room_for_one(scene: Node3D) -> int:
	var others: int = 80_000
	while scene._parity._offered > 1 and others < 95_000:
		others += 100
		_run_scene(scene, others, 1)
	assert_eq(scene._parity._offered, 1)
	return others


# Long enough for the peak to be forgotten and the pause to pass, in steps of _run_scene.
const LONG := 48


func test_hulls_turned_on_well_after_the_start_are_drawn() -> void:
	var scene: Node3D = await _scene_with_clusters()
	_run_scene(scene, 0, 4)
	assert_eq(scene._parity.hull_count, 2)
	assert_true(scene._parity._hull_inst.visible)
	scene.queue_free()
	await get_tree().process_frame


func test_hulls_without_room_say_so_once_and_come_back_by_themselves() -> void:
	const FULL := 95_000
	var scene: Node3D = await _scene_with_clusters()
	var parity: Node = scene._parity
	scene.hud.visible = false
	_run_scene(scene, FULL)
	assert_eq([parity.max_hulls, parity.hull_count], [0, 0], "a frame full of people")
	assert_ne(scene.hud._notice_text, parity.NO_ROOM, "nobody would see it on a closed panel")
	scene.hud.visible = true
	_run_scene(scene, FULL, 1)
	assert_eq(scene.hud._notice_text, parity.NO_ROOM)
	assert_true(scene.hud._notice_active())
	scene.hud._notice_text = ""
	_run_scene(scene, FULL, 40)
	assert_eq(scene.hud._notice_text, "", "once is enough")
	_run_scene(scene, 0, LONG)
	assert_eq(parity.hull_count, 2, "they left, and nobody touched the switch")
	assert_true(parity._hull_inst.visible)
	_run_scene(scene, FULL)
	assert_eq([parity.hull_count, scene.hud._notice_text], [0, ""], "nor again when they return")
	for i: int in 3:
		parity.handle_control("hulls_cycle")
	_run_scene(scene, FULL)
	assert_eq(scene.hud._notice_text, parity.NO_ROOM, "but again for somebody who switches them on anew")
	scene.queue_free()
	await get_tree().process_frame


func test_hulls_come_back_after_most_of_them_were_cut() -> void:
	var scene: Node3D = await _scene_with_clusters(32)
	var parity: Node = scene._parity
	scene.hud.visible = true
	_run_scene(scene)
	assert_eq(parity.hull_count, 32)
	var crowd: int = _leave_room_for_one(scene)
	_run_scene(scene, crowd, 20)
	assert_eq(parity.hull_count, 1, "room for one")
	assert_eq(scene.hud._notice_text, parity.SOME_ROOM % [1, 32])
	_run_scene(scene, crowd, 80)
	assert_eq(parity.hull_count, 1)
	_run_scene(scene, 0, 12)
	assert_eq(parity.hull_count, 1, "not the moment the crowd turns away")
	_run_scene(scene, 0, LONG)
	assert_eq(parity.hull_count, 32, "all of them")
	scene.queue_free()
	await get_tree().process_frame


func test_the_switch_cycled_while_most_are_cut_asks_anew() -> void:
	var scene: Node3D = await _scene_with_clusters(32)
	var parity: Node = scene._parity
	_run_scene(scene)
	var crowd: int = _leave_room_for_one(scene)
	_run_scene(scene, crowd, 20)
	assert_eq(parity.hull_count, 1)
	var most: int = 0
	for i: int in 3:
		parity.handle_control("hulls_cycle")
		for k: int in 6:
			_run_scene(scene, crowd, 1)
			most = maxi(most, parity.hull_count)
	assert_eq([parity.hull_source, parity.hull_count, most], [1, 1, 1], "still no room, and no flash of all of them")
	parity.handle_control("hulls_cycle")
	_run_scene(scene, 0, 10)             # the crowd has gone, and its peak is forgotten
	parity.handle_control("hulls_cycle")
	parity.handle_control("hulls_cycle")
	_run_scene(scene, 0, 4)
	assert_eq(parity.hull_count, 32, "at once for somebody who switches them on")
	scene.queue_free()
	await get_tree().process_frame


func test_hulls_with_room_say_nothing() -> void:
	var scene: Node3D = await _scene_with_clusters()
	scene.hud.visible = true
	_run_scene(scene)
	assert_eq(scene.hud._notice_text, "")
	scene.queue_free()
	await get_tree().process_frame
