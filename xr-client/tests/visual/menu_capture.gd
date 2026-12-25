extends SceneTree
## Screenshots of every place of the panel, of the menus in the scene and of the voice card,
## through the headset's camera at their real size, before a graph of made-up nodes. No headset
## and no server. Run with a display and --rendering-method gl_compatibility at 1440x1200;
## output: the folder CAP_OUT.
const DT := 1.0 / 90.0
## 60 degrees over 1200 px is 20 px a degree, a little coarser than a Quest 3 (25).
const FOV := 60.0
const HudIa := preload("res://scripts/hud_ia.gd")

var scene: Node3D
var voice: Node
var out: String = OS.get_environment("CAP_OUT")
## One name, or "" for all of them.
var only: String = OS.get_environment("CAP_ONLY")


func _initialize() -> void:
	call_deferred("capture")


func _step(n: int) -> void:
	for i: int in n:
		scene._physics_process(DT)
		if voice.card != null:
			voice.card.step(0.0)
		await process_frame


func _shot(shot_name: String) -> void:
	if only != "" and not shot_name.contains(only):
		return
	await _step(6)
	await RenderingServer.frame_post_draw
	root.get_texture().get_image().save_png(out.path_join("%s.png" % shot_name))
	print("MENU_CAPTURE ", shot_name)


func capture() -> void:
	scene = load("res://scenes/GraphScene.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	await process_frame
	scene.set_physics_process(false)
	voice = scene._voice
	voice.set_physics_process(false)
	scene._vc_conn.close()
	scene._start.settle()
	for l: Node3D in scene._offline_labels.values():
		l.visible = false
	scene._vc_conn._connected = true
	_graph()
	var eye: XRCamera3D = scene.get_node("XROrigin3D/XRCamera3D")
	eye.current = true
	eye.fov = FOV
	eye.position = Vector3(0.0, 1.6, 0.0)
	var box: Vector3 = scene._volumes[&"knowledge"].global_position
	eye.look_at(Vector3(box.x, eye.global_position.y, box.z))
	scene._sync_hud_backend()
	await _step(90)
	_fill(scene.hud)
	scene.summon_hud()
	for id: String in HudIa.page_ids():
		scene.hud.show_page(id)
		if id == "find":
			scene._on_find("find_top")
		await _shot("%s-%s" % [HudIa.place_of(id), id])
	scene.hud.show_page("find")
	scene.hud.find_pages.open_name_keyboard()
	await _shot("find-keyboard")
	scene.hud.show_page("arrange")
	scene.hud.layout_pages.reset.pressed.emit()
	await _shot("layout-press-again")
	scene.hud.set_people([], false)
	scene.hud.show_page("agent_options")
	scene.hud.agents_pages.demo.pressed.emit()
	await _shot("agents-unknown-room")
	scene.hud.show_page("room")
	await _shot("room-unknown-room")
	scene.hud.set_people(["Ada, at a desk", "Grace, in a headset"])
	scene.hud.show_page("view")
	scene.hud._on_connection_status(false)
	scene.hud.flash_notice("Your role does not allow this. Ask an administrator of the server for the editor role.")
	await _shot("not-connected-and-a-notice")
	scene.hud.flash_notice("Pair this headset in the web control centre: device key %s, code ABCD-2345 (valid 5 minutes)." % "a1b2".repeat(16))
	await _shot("a-long-notice")
	scene.hud._on_connection_status(true)
	scene.hud.flash_notice("", 0.0)
	voice.set_process(false)
	scene.hud.set_voice_live(true)
	await _shot("mic-on")
	scene.hud.set_voice_live(false)
	scene.hud.set_voice_sending(true)
	await _shot("mic-sending")
	scene.hud.set_voice_sending(false)
	scene.hud.set_muted(true)
	await _shot("mic-muted")
	scene.hud.set_muted(false)
	scene.hud.show_case("case-7", "Share “Violet Gate” with the whole server?")
	await _shot("decision")
	scene.hud.forget_case("case-7")
	await _tasks()
	await _results()
	voice._say("“go to violet gate”", "Going to Violet Gate.", voice.VoiceCard.BLUE, 0.0)
	await _shot("voice-with-the-panel")
	scene.hud.position = Vector3(6.0, 1.0, 6.0)
	voice._say("“go to violet gate”", "Going to Violet Gate.", voice.VoiceCard.BLUE, 0.0)
	await _shot("voice-without-the-panel")
	voice.set_muted(true)
	scene.hud.set_muted(true)
	voice._say(voice.MUTED_TITLE, "Press Unmute on the panel to be heard.", voice.VoiceCard.AMBER, 0.0)
	await _shot("voice-muted")
	voice.set_muted(false)
	scene.hud.set_muted(false)
	voice._say("You can say", voice.help_text(), voice.VoiceCard.BLUE, 0.0)
	await _shot("voice-help")
	voice.card_away()
	var id := 3
	var at: Vector3 = scene._volumes[&"knowledge"].world_from_content(scene._vc_conn.node_position(id))
	eye.look_at(at)
	scene._radial_node_id = id
	scene.open_menu(scene._node_menu.items(id, [{"label": "", "action": ""}, {"label": "", "action": ""}]), at, "The Gate at the End of a Long Harbour Wall")
	await _shot("node-menu")
	scene.hud.set_people([], false)
	for i: int in scene._radial._items.size():
		if scene._radial._items[i].has("again"):
			scene._radial._buttons[i].pressed.emit()
	await _shot("node-menu-unknown-room")
	scene.open_menu([{"label": "→  is part of  (12)", "action": "a"}, {"label": "→  relates to  (3)", "action": "b"},
			{"label": "←  is described by  (1)", "action": "c"}], at, "Bring in what “The Gate at the End of a Long Harbour Wall” is joined to")
	await _shot("relations")
	scene._open_top_labels_radial(scene.right_controller)
	scene.open_menu(scene._radial._items, at, scene._radial._title)
	await _shot("best-connected")
	scene._on_radial_item_selected("close")
	_graph(1500)
	eye.fov = 90.0
	eye.look_at(Vector3(box.x, eye.global_position.y, box.z))
	scene.summon_hud()
	scene.hud.global_transform = Transform3D(Basis(Vector3.UP, 0.85), eye.global_position) \
			* Transform3D(Basis.IDENTITY, -eye.global_position) * scene.hud.global_transform
	eye.rotate_y(0.4)
	scene.hud.show_page("agents")
	await _step(60)
	await _shot("panel-beside-a-busy-graph")
	scene.queue_free()
	await process_frame
	quit(0)


# The card of a task for an agent, in each of its states. The longest text is the last.
func _tasks() -> void:
	var tasks: RefCounted = voice.tasks
	tasks._proposal = "p"
	tasks._agent = "Atlas"
	tasks._text = "read the vile cape page and write down what is missing"
	tasks._board = "Work"
	tasks._column = "Atlas"
	tasks._key = "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e"
	tasks._warning = "Another agent here has a name that looks the same. This agent's name mixes letters of different scripts."
	tasks._unknown = "“vile cape” is not in your graph."
	for state: Array in [["shown", tasks.Step.SHOWN], ["signing", tasks.Step.SIGNING], ["kept", tasks.Step.KEPT], ["dropping", tasks.Step.DROPPING]]:
		tasks.at = state[1]
		tasks._why = "The card is on the board, but the agent was not asked. The forum refused that: blocked: zone access denied."
		tasks._show()
		await _shot("task-" + state[0])
	tasks.at = tasks.Step.SHOWN
	tasks._warning = ""
	tasks._text = "compare every page about gates with its sources ".repeat(9).left(400)
	tasks._show()
	var at: String = scene._vc_conn.ws_base
	for base: Array in [["wss://home.local:3001", ""], ["ws://192.0.2.7:3001", "-unencrypted"]]:
		scene._vc_conn.ws_base = base[0]
		tasks._show()
		await _shot("task-longest" + base[1])
	tasks._text = "tidy\u202e the \u200bnotes"
	tasks._show()
	await _shot("task-not-to-be-seen")
	scene._vc_conn.ws_base = at
	tasks._forget()


# An agent's result, as the forum's board has it.
func _results() -> void:
	var d: Node = scene.hud.decisions
	var r: Dictionary = {"request": "r", "from": "Atlas", "title": "Compare the page on Violet Gate with its sources",
			"text": "Compare the page on Violet Gate with its sources and write down what is missing.", "column": "Review",
			"result": "https://pods.example/atlas/results/violet-gate.md#sha256=" + "0f".repeat(32),
			"run": "https://pods.example/atlas/runs/2026-12-25-17", "shown": "s"}
	for state: String in ["unencrypted", "shown", "longest", "too-long", "signed"]:
		d.results._base = "http://192.0.2.7:3001" if state == "unencrypted" else "https://home.local:3001"
		match state:
			"longest":
				r["text"] = "compare every page about gates with its sources ".repeat(9).left(400)
			"too-long":
				r["text"] = "compare every page about gates with its sources ".repeat(40)
			"signed":
				r["text"] = "Compare the page on Violet Gate with its sources."
				r["signed"] = {"action": "approve", "reasoning": "It reads well."}
		d.results.on_list(true, 200, JSON.stringify({"set_up": true, "results": [r]}))
		scene.hud.open_case("result:r")
		await _shot("result-" + state)
	d.results.on_list(true, 200, JSON.stringify({"set_up": true, "results": []}))


# A day's work, as the scene would report it.
func _fill(hud: Node) -> void:
	hud._on_connection_status(true)
	hud.set_server_line("server.local:3001")
	hud.set_room(scene.DEFAULT_ROOM_URN)
	hud.set_people(["Ada, at a desk", "Grace, in a headset"])
	hud.set_edge_readout("Edges 10,000 of 44,210 drawn")
	hud.set_back("going to “Violet Gate”", 1)
	hud.set_swarm_roster([
		{"id": 11, "name": "Atlas", "status": 1, "target": "Violet Gate", "task": "comparing two sources"},
		{"id": 12, "name": "Birch", "status": 4, "target": "", "task": "no word for 12 min"},
		{"id": 13, "name": "Cedar", "status": 2, "target": "North Gate", "task": "cannot read the page"},
		{"id": 14, "name": "Dune", "status": 0, "target": "", "task": ""},
		{"id": 15, "name": "Elm", "status": 3, "target": "Floodgates", "task": "wrote a summary"}])
	hud.decisions.cases = {"case-9": "Publish “North Gate”?"}
	hud.cases_changed()
	hud.set_memory_cloud_state(true, "Memory: 6000", "Namespace")
	hud.set_memory_presets(["What did we decide about gates?", "Ports and harbours", "Open questions", "This week"])
	hud.set_memory_hits("Three answers in 0.2 s", [
		{"line": "project-state: gates are drawn as violet boxes", "row": 4, "has_position": true},
		{"line": "patterns: a harbour wall needs two gates", "row": 9, "has_position": true},
		{"line": "decisions: no gate without a keeper", "row": -1, "has_position": true}])
	hud.set_marked_vars([{"var": "v1", "label": "Violet Gate"}, {"var": "v2", "label": "North Gate"}])
	hud.set_query_preview("2 nodes marked, 1 edge between them", 14, false, false)
	hud.set_query_edges(true)
	hud.set_visual_modes(0, 1, 12)
	hud.render_forces("Repulsion", 0, 6, true, [
		{"label": "Strength", "value": "120", "hint": "How hard nodes push one another away"},
		{"label": "Reach", "value": "400", "hint": "How far the push is felt"}])


func _graph(many: int = 60) -> void:
	var names: Array[String] = ["Violet Gate", "North Gate", "The Gate at the End of a Long Harbour Wall", "Gate Keepers", "Floodgates"]
	var b := PackedByteArray([3])
	var nodes: Array = []
	var edges: Array = []
	for i: int in many:
		var rec := PackedByteArray()
		rec.resize(52)
		rec.encode_u32(0, 0x40000000 | (i + 1))
		var r: float = 4.6 * sqrt(float(i) / float(many))
		for k: int in 3:
			rec.encode_float(4 + 4 * k, [cos(i * 2.399963) * r, sin(i * 2.399963) * r, sin(i * 1.7) * 2.0][k])
		b.append_array(rec)
		nodes.append({"id": i + 1, "label": names[i] if i < names.size() else "Concept %d" % (i + 1), "type": "page"})
		if i > 0:
			edges.append({"id": "e%d" % i, "source_id": i + 1, "target_id": (i * 7 + 3) % i + 1, "weight": 1.0})
	scene._vc_conn.client.ingest_text(JSON.stringify({"type": "initialGraphLoad", "nodes": nodes, "edges": edges}))
	scene._vc_conn.client.ingest(b)
