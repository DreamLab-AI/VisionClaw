extends "res://addons/gut/test.gd"

# Hold to talk (ADR-2262) in the production scene: every way the microphone must stop, what a
# press may and may not start, and what each sentence does. The microphone and the socket are
# stand-ins; the grammar, the search and the scene are the real ones.

const NetTrust := preload("res://scripts/net_trust.gd")
const State := preload("res://scripts/voice_control.gd").State
const DT := 0.1
const XrPrefs := preload("res://scripts/xr_prefs.gd")
const GraphParity := preload("res://scripts/graph_parity.gd")


class Mic:
	extends RefCounted
	signal answered(granted: bool)
	var allowed := true
	var asked := 0
	var works := true
	var gives := true
	var running := false
	var starts := 0

	func granted() -> bool:
		return allowed

	func ask() -> void:
		asked += 1

	func start() -> bool:
		starts += 1
		running = works
		return works

	func stop() -> void:
		running = false

	func rate() -> float:
		return 48000.0

	# Each read comes `every_usec` after the last and finds this share of what was due.
	var clock := 0
	var every_usec := 100000
	var share := 1.0
	var buffer := 48000
	var cable := true

	func room() -> int:
		return buffer

	func now_usec() -> int:
		return clock

	func on_a_cable() -> bool:
		return cable

	func read() -> PackedVector2Array:
		var out := PackedVector2Array()
		clock += every_usec
		if running and gives:
			out.resize(mini(roundi(every_usec * 0.048 * share), buffer))
			out.fill(Vector2(0.1, 0.1))
		return out


class Link:
	extends RefCounted
	var url := ""
	var opened := 0
	var log: Array[String] = []
	var frames := 0
	var signed: Array[Dictionary] = []
	var events: Array[Dictionary] = []
	var id := 0
	var slow := false
	var said: Array[String] = []

	func speak(line: String) -> void:
		log.append("speak")
		said.append(line)

	var asked: Array[Dictionary] = []   # tasks proposed
	var about: Array[String] = []       # what was said of a proposal

	func propose(agent: int, text: String) -> int:
		asked.append({"agent": agent, "text": text})
		return asked.size()

	func confirm(proposal: String, node: int, key: String, shown: Dictionary) -> void:
		about.append("confirm " + proposal)
		signed.append(shown.merged({"node": node, "key": key}))

	func withdraw(proposal: String) -> void:
		about.append("withdraw " + proposal)

	func propose_again(proposal: String) -> int:
		about.append("again " + proposal)
		return 900

	func last_task() -> void:
		about.append("last")

	func hush() -> void:
		log.append("hush")

	func open(to: String, _secret: String) -> bool:
		url = to
		opened += 1
		return true

	func close() -> void:
		log.append("close")
		slow = false

	func start(_rate: float) -> int:
		id += 1
		frames = 0
		log.append("start")
		return id

	func push(f: PackedVector2Array) -> void:
		frames += f.size()

	func sending() -> bool:
		return slow

	func finish() -> void:
		log.append("finish")

	func cancel() -> void:
		log.append("cancel")

	func poll() -> Array[Dictionary]:
		var out := events
		events = []
		return out


class Reply:
	extends Node
	var speaking := false
	var frames := 0
	var finished := false

	func begin() -> void:
		speaking = true
		finished = false

	func add(f: PackedVector2Array) -> void:
		frames += f.size()

	func finish() -> void:
		finished = true

	func stop() -> void:
		speaking = false

	func is_speaking() -> bool:
		return speaking

	func step(_delta: float) -> void:
		if finished:
			speaking = false


var _scene: Node3D = null
var _voice: Node = null
var _mic: Mic = null
var _link: Link = null


func before_each() -> void:
	_scene = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(_scene)
	await get_tree().process_frame
	_scene.set_physics_process(false)
	_voice = _scene._voice
	_voice.set_physics_process(false)
	_mic = Mic.new()
	_link = Link.new()
	_voice.mic = _mic
	_voice.link = _link
	_mic.answered.connect(_voice._on_permission)
	_scene._nostr_secret_present = true
	# The scene dialled a server that is not there. Its failure, arriving in the middle of a
	# slow run, would take the connection away under a test that had set it up.
	var client: Object = _scene._vc_conn.client
	for c: Dictionary in client.get_signal_connection_list("connection_changed"):
		client.disconnect("connection_changed", c["callable"])
	_scene._vc_conn.ws_base = "wss://server.local:3001"
	_scene._vc_conn._connected = true
	(_scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).current = true  # as in a session


func after_each() -> void:
	for conn: Node in _scene._conns.values():
		conn.close()
	_scene._presence_client.close()
	_scene.queue_free()
	_scene = null
	await get_tree().process_frame


func _ready_to_hear() -> void:
	_voice.set_on(true)
	_voice.step(DT, false)
	_link.events = [{"kind": "ready", "configured": true}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_eq(_voice.state, State.READY)


func _hold(steps: int) -> void:
	for i: int in steps:
		_voice.step(DT, true)


func _hear(text: String) -> void:
	_hold(5)
	_voice.step(DT, false)
	assert_eq(_voice.state, State.RECOGNISING, "after “%s”" % text)
	_link.events = [{"kind": "utterance", "id": _link.id, "state": "heard", "text": text}] as Array[Dictionary]
	_voice.step(DT, false)


func _card() -> String:
	return _voice.card.text() if _voice.card != null else ""


func _load_graph(labels: Array) -> void:
	var nodes: Array = []
	var b := PackedByteArray([3])
	for i: int in labels.size():
		nodes.append({"id": i + 1, "label": labels[i], "type": "page"})
		var rec := PackedByteArray()
		rec.resize(52)
		rec.encode_u32(0, 0x40000000 | (i + 1))
		rec.encode_float(4, float(i))
		b.append_array(rec)
	_scene._vc_conn.client.ingest_text(JSON.stringify({"type": "initialGraphLoad", "nodes": nodes, "edges": []}))
	_scene._vc_conn.client.ingest(b)


func _label(id: int) -> String:
	return str(_scene._vc_conn.client.label_of(id))


# --- turning it on ---------------------------------------------------------------------

func test_it_is_off_at_the_start_and_the_control_then_does_nothing() -> void:
	assert_false(_voice.is_on())
	_hold(20)
	_voice.step(DT, false)
	assert_eq(_mic.starts, 0)
	assert_eq(_link.opened, 0, "no connection is made for it either")
	assert_eq(_card(), "")


func test_the_hud_switch_turns_it_on_over_the_graphs_own_connection() -> void:
	_scene.hud.settings_pages.voice.pressed.emit()
	_voice.step(DT, false)
	assert_eq(_link.url, "wss://server.local:3001/ws/speech")
	assert_eq(_mic.starts, 0, "being on is not listening")
	assert_true(_scene.hud.settings_pages.voice_hold.disabled, "nothing to hold until the server is ready")
	_link.events = [{"kind": "ready", "configured": true}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_false(_scene.hud.settings_pages.voice_hold.disabled)
	_scene.hud.settings_pages.voice.pressed.emit()
	assert_false(_voice.is_on())


func test_a_server_without_a_recogniser_is_said_plainly() -> void:
	_voice.set_on(true)
	_voice.step(DT, false)
	_link.events = [{"kind": "ready", "configured": false}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_false(_voice.is_on())
	assert_string_contains(_scene.hud.settings_pages.voice_line.text, "no speech recogniser")


func test_nothing_goes_unencrypted_to_an_address_outside() -> void:
	for outside: String in ["ws://203.0.113.7:3001", "ws://100.64.0.1:3001", "ws://[2606:4700::1111]:3001", "ws://[::ffff:8.8.8.8]:3001", "ws://two words"]:
		_scene._vc_conn.ws_base = outside
		_voice.set_on(true)
		assert_false(_voice.is_on(), outside)
		assert_eq(_link.opened, 0, "nothing is dialled")
		assert_string_contains(_line(), "not encrypted")
	# Nor after a move to such a server.
	_scene._vc_conn.ws_base = "ws://192.168.0.2:3001"
	_ready_to_hear()
	_hold(5)
	_scene._vc_conn.ws_base = "ws://203.0.113.7:3001"
	_voice.server_changed()
	assert_false(_voice.is_on())
	assert_false(_mic.running)
	assert_string_contains(_line(), "not on your local network")


func _line() -> String:
	return _scene.hud.settings_pages.voice_line.text


func test_unencrypted_at_home_it_works_and_says_who_could_listen() -> void:
	for home: String in ["ws://192.168.0.2:3001", "ws://172.17.0.2:3001", "ws://[fd00::7]:3001", "ws://server.local:3001"]:
		_scene._vc_conn.ws_base = home
		assert_false(_line().contains(_voice.EXPOSED), "off, there is nothing to hear")
		_mic.allowed = false
		_voice.set_on(true)
		assert_string_contains(_line(), _voice.EXPOSED, "before the microphone is even allowed")
		_mic.allowed = true
		_mic.answered.emit(true)
		assert_eq(_link.log.count("start"), 0, "before anything is said")
		assert_string_contains(_card(), _voice.EXPOSED)
		_ready_to_hear()
		assert_eq(_link.url, home + "/ws/speech")
		assert_string_contains(_line(), _voice.EXPOSED)
		_hold(5)
		assert_true(_mic.running)
		assert_string_contains(_card(), _voice.EXPOSED, "and while it listens")
		_voice.set_muted(true)
		assert_string_contains(_line(), _voice.EXPOSED)
		_voice.set_muted(false)
		_voice.step(DT, false)
		_voice.set_on(false)
		assert_false(_line().contains(_voice.EXPOSED))
		_link.log.clear()


# Whoever passes the traffic on can change the words that come back.
func test_unencrypted_no_command_does_more_than_move_the_wearer_or_the_view() -> void:
	_load_graph(["Harbour 1", "Harbour 2"])
	_scene._vc_conn.ws_base = "ws://192.168.0.2:3001"
	_ready_to_hear()
	watch_signals(_scene.hud)
	var said := {
		"find": "go to harbour", "choose": "two", "dismiss": "cancel", "open_document": "open page",
		"clear_selection": "clear selection", "fit_view": "fit view", "back": "go back",
		"show": "hide agents", "place": "legend", "labels": "hide labels", "next_volume": "next box",
		"volume": "switch to ontology", "help": "help", "mute": "mute",
	}
	assert_eq(said.keys().size(), _voice.WITHOUT_ENCRYPTION.size())
	for kind: String in said:
		assert_has(_voice.WITHOUT_ENCRYPTION, kind)
		var names := PackedStringArray()
		for vid: StringName in _voice._visible_volumes():
			names.append(str(_scene.VOLUME_BINDINGS[vid]["name"]))
		if kind == "dismiss":
			_hear("go to harbour")
		assert_eq(str(VoiceGrammar.parse(said[kind], names, not _voice._choices.is_empty()).get("kind")), kind)
		_hear(said[kind])
		assert_false(_card().contains(_voice.NEEDS_ENCRYPTION), kind)
		assert_eq(_scene._any_grab_id(), -1, kind)
		assert_eq(_scene._vc_conn.ws_base, "ws://192.168.0.2:3001", kind)
		for http: HTTPRequest in _scene.find_children("*", "HTTPRequest", true, false):
			if http.name not in [&"DocHttp"]:
				assert_eq(http.get_http_client_status(), HTTPClient.STATUS_DISCONNECTED, "%s asks through %s" % [kind, http.name])
	assert_signal_not_emitted(_scene.hud, "control_pressed")
	assert_signal_not_emitted(_scene.hud, "decision_submitted")


# Somebody who changes the words could have a signed request sent, read what comes back or use the
# request again. So what they can have said is said, and two real servers listen for anything at all:
# one where the signed requests go, one at the other end of the graph's socket.
func test_unencrypted_nothing_that_can_be_said_has_the_headset_ask_the_server() -> void:
	var asked := TCPServer.new()
	assert_eq(asked.listen(0, "127.0.0.1"), OK)
	OS.set_environment("XR_BACKEND_HTTP", "http://127.0.0.1:%d" % asked.get_local_port())
	_scene._sync_hud_backend()
	assert_eq(_scene._memory_cloud._http_base, _scene._http_base(), "precondition: it asks our server")
	var graph := TCPServer.new()
	assert_eq(graph.listen(0, "127.0.0.1"), OK)
	var peer := WebSocketPeer.new()
	peer.supported_protocols = ["visionclaw"]
	_scene._vc_conn.client.connect_to_url("ws://127.0.0.1:%d" % graph.get_local_port(), "")
	for i: int in 600:
		_scene._vc_conn.client.poll()
		peer.poll()
		if graph.is_connection_available():
			peer.accept_stream(graph.take_connection())
		if i > 60 and peer.get_ready_state() == WebSocketPeer.STATE_OPEN:
			break
		await get_tree().process_frame
	assert_eq(peer.get_ready_state(), WebSocketPeer.STATE_OPEN, "precondition")
	_load_graph(["Harbour 1", "Harbour 2"])
	_scene._vc_conn.ws_base = "ws://192.168.0.2:3001"
	_ready_to_hear()
	# What graph_parity.gd asks every few seconds, whatever is said.
	var by_the_clock: Array[String] = ["GET " + GraphParity.SETTLE_PATH, "GET " + GraphParity.DEMO_PATH]
	# What it asks once, and again every few seconds until it is answered. So it is answered before
	# anything is said, and whatever asks for it after that is asked by a word.
	var answered: Array[String] = ["GET " + GraphParity.PHYSICS_PATH, "GET " + GraphParity.VISUAL_PATH]
	var heard := func(say: String) -> String:
		_hear(say)
		var got: String = ""
		for i: int in 8:
			_scene._vc_conn.client.poll()
			peer.poll()
			await get_tree().process_frame
		while asked.is_connection_available():
			var one: StreamPeerTCP = asked.take_connection()
			for i: int in 60:
				one.poll()
				if one.get_available_bytes() > 0:
					break
				await get_tree().process_frame
			var line: String = one.get_utf8_string(one.get_available_bytes()).get_slice(" HTTP", 0)
			if line in answered:
				one.put_data("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_utf8_buffer())
			elif line not in by_the_clock:
				got += line + " "
		while peer.get_available_packet_count() > 0:
			var frame: String = peer.get_packet().get_string_from_utf8()
			if not frame.begins_with('{"type":"ping"'):  # it keeps time by itself
				got += frame
		return got
	var parity: Node = _scene._parity
	var has_read := func() -> bool:
		return not (parity._physics_wanted or parity._physics_inflight or parity._physics_retry_in > 0.0 \
				or parity._visual_wanted or parity._visual_inflight or parity._visual_retry_in > 0.0)
	for i: int in 100:
		await heard.call("help")  # the client's own greetings
		if has_read.call():
			break
	assert_true(has_read.call(), "precondition: nothing is left to be asked again")
	answered.clear()
	var all: PackedStringArray = VoiceGrammar.shows_and_places()
	assert_has(all, "show memory")
	assert_has(all, "hide agents")
	assert_has(all, "agents")
	assert_has(all, "server")
	# Each from both sides: shown when it was hidden, and hidden when it was shown.
	all += all + PackedStringArray(["go to harbour", "two", "clear selection", "fit view", "go back", "next box", "switch to ontology", "help"])
	for say: String in all:
		assert_eq(await heard.call(say), "", "“%s”" % say)
		assert_eq(_card().contains(_voice.NEEDS_ENCRYPTION), say in ["show memory", "agents"], say)
	assert_false(_scene._memory_cloud.is_enabled())
	# Shown by hand, it may be hidden by voice.
	_scene._memory_cloud._enabled = true
	assert_eq(await heard.call("hide memory"), "")
	assert_false(_scene._memory_cloud.is_enabled())
	# With encryption it is asked for, and the servers above do see it.
	_scene._vc_conn.ws_base = "wss://192.168.0.2:3001"
	assert_eq(await heard.call("show memory"), "GET /api/memory-cloud ")
	assert_eq(await heard.call("agents"), "GET /api/bots/data ")
	OS.unset_environment("XR_BACKEND_HTTP")
	peer.close()


func test_a_command_added_later_is_refused_without_encryption_until_it_is_allowed() -> void:
	_ready_to_hear()
	var vids: Array[StringName] = _voice._visible_volumes()
	for base: String in ["ws://192.168.0.2:3001", "ws://server.local:3001"]:
		_scene._vc_conn.ws_base = base
		_voice._carry_out({"kind": "added_later"}, "do it", vids)
		assert_string_contains(_card(), _voice.NEEDS_ENCRYPTION, base)
	for base: String in ["wss://server.local:3001", "ws://127.0.0.1:3001"]:
		_scene._vc_conn.ws_base = base
		_voice._carry_out({"kind": "added_later"}, "do it", vids)
		assert_false(_card().contains(_voice.NEEDS_ENCRYPTION), base)


func test_encrypted_or_on_this_device_there_is_no_such_warning() -> void:
	for base: String in ["wss://server.local:3001", "wss://203.0.113.7:3001", "ws://127.0.0.1:3001", "ws://localhost:3001", "ws://[::1]:3001"]:
		_scene._vc_conn.ws_base = base
		_ready_to_hear()
		assert_false(_line().contains(_voice.EXPOSED), base)
		_hold(5)
		assert_true(_mic.running, base)
		assert_false(_card().contains(_voice.EXPOSED), base)
		_voice.set_on(false)


# Only the connection can tell where a name leads, and it may lead elsewhere the next time.
func test_a_name_that_turns_out_to_lead_outside_turns_voice_off_and_says_why() -> void:
	_scene._vc_conn.ws_base = "ws://server.example.org:3001"
	_ready_to_hear()
	_hold(5)
	_link.events = [{"kind": "closed"}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_true(_voice.is_on(), "it tries again")
	for i: int in 30:
		_voice.step(DT, false)
	assert_eq(_link.opened, 2)
	_link.events = [{"kind": "failed", "problem": JSON.stringify({"kind": "exposed", "authority": "server.example.org:3001", "detail": "203.0.113.7"})}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_false(_voice.is_on())
	assert_string_contains(_line(), "not on your local network")
	assert_string_contains(_card(), "not on your local network")
	for i: int in 400:
		_voice.step(DT, false)
	assert_eq(_link.opened, 2, "and does not try again")


func test_a_server_too_old_to_sign_in_to_safely_turns_voice_off_and_says_why() -> void:
	_scene._vc_conn.ws_base = "ws://192.168.0.2:3001"
	_ready_to_hear()
	_link.events = [{"kind": "failed", "problem": JSON.stringify({"kind": "old_server", "authority": "192.168.0.2:3001", "detail": ""})}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_false(_voice.is_on())
	assert_string_contains(_line(), "too old")


func test_the_warning_goes_and_comes_with_the_server() -> void:
	_ready_to_hear()
	assert_false(_line().contains(_voice.EXPOSED))
	_scene._vc_conn.ws_base = "ws://192.168.0.2:3001"
	_voice.server_changed()
	assert_true(_voice.is_on())
	assert_string_contains(_line(), _voice.EXPOSED)
	assert_string_contains(_card(), _voice.EXPOSED, "said before the first word to this server")
	_scene._vc_conn.ws_base = "wss://server.local:3001"
	_voice.server_changed()
	assert_false(_line().contains(_voice.EXPOSED))


func test_an_address_says_whether_it_is_a_number_outside() -> void:
	assert_true(bool(ServerTrust.read_address("ws://203.0.113.7:1")["outside"]))
	assert_false(bool(ServerTrust.read_address("ws://10.0.0.7:1")["outside"]))
	assert_false(bool(ServerTrust.read_address("ws://server.example.org:1")["outside"]), "a name says nothing")


func test_without_a_key_there_is_no_voice() -> void:
	_scene._nostr_secret_present = false
	_voice.set_on(true)
	assert_false(_voice.is_on())


# --- the permission prompt -----------------------------------------------------------------

func test_a_press_let_go_or_held_through_the_permission_prompt_records_nothing() -> void:
	_mic.allowed = false
	_voice.set_on(true)
	assert_eq(_mic.asked, 1)
	_hold(3)
	_scene._set_hands_focus(false)  # the prompt takes the focus
	_voice.step(DT, false)          # let go under it
	_mic.answered.emit(true)
	_scene._set_hands_focus(true)
	_voice.step(DT, false)
	assert_eq(_mic.starts, 0)
	# Held through it: still nothing, until it is let go and pressed anew.
	_voice.turn_off("")
	_voice.set_on(true)
	_hold(3)
	_mic.answered.emit(true)
	_voice.step(DT, true)
	_link.events = [{"kind": "ready", "configured": true}] as Array[Dictionary]
	_hold(10)
	assert_eq(_voice.state, State.READY)
	assert_eq(_mic.starts, 0)
	_voice.step(DT, false)
	_hold(1)
	assert_eq(_mic.starts, 1)


func test_a_refusal_or_a_change_of_mind_leaves_it_off() -> void:
	_mic.allowed = false
	_voice.set_on(true)
	_mic.answered.emit(false)
	assert_false(_voice.is_on())
	assert_string_contains(_scene.hud.settings_pages.voice_line.text, "not allowed")
	_voice.set_on(true)
	_voice.set_on(false)
	_mic.answered.emit(true)
	assert_false(_voice.is_on())
	_voice.step(DT, false)
	assert_eq(_link.opened, 0)


# --- every way it stops ------------------------------------------------------------------

func test_it_records_while_held_and_stops_at_release() -> void:
	_ready_to_hear()
	_hold(5)
	assert_true(_mic.running)
	assert_true(_scene.hud._mic_badge.visible, "seen on every page")
	assert_string_contains(_card(), "Mic on")
	_voice.step(DT, false)
	assert_false(_mic.running)
	assert_false(_scene.hud._mic_badge.visible)
	assert_eq(_link.log.slice(-2), ["start", "finish"])
	assert_gt(_link.frames, 20000)


func test_focus_headset_connection_and_switch_each_stop_it_and_use_nothing() -> void:
	var ways: Dictionary = {
		"the headset's menu": func() -> void: _scene._set_hands_focus(false); _scene._set_hands_focus(true),
		"the app paused": func() -> void: _scene.propagate_notification(NOTIFICATION_APPLICATION_PAUSED); _scene.propagate_notification(NOTIFICATION_APPLICATION_RESUMED),
		"the window losing focus": func() -> void: _scene.propagate_notification(NOTIFICATION_APPLICATION_FOCUS_OUT),
		"the headset taken off": func() -> void: _voice._on_presence(false),
		"the graph's connection lost": func() -> void: _scene._on_conn_connected_changed(&"visionclaw", false),
		"voice's own connection lost": func() -> void: _link.events = [{"kind": "closed"}] as Array[Dictionary]; _voice.step(DT, true),
		"voice turned off": func() -> void: _voice.set_on(false),
		"a refusal by the server": func() -> void: _link.events = [{"kind": "utterance", "id": _link.id, "state": "failed", "text": "Busy."}] as Array[Dictionary]; _voice.step(DT, true),
		"a role taken away": func() -> void: _link.events = [{"kind": "refused", "text": "Not permitted."}] as Array[Dictionary]; _voice.step(DT, true),
	}
	for way: String in ways:
		_voice.turn_off("")
		_voice.step(DT, false)
		_ready_to_hear()
		_hold(5)
		assert_true(_mic.running, way)
		_link.log.clear()
		(ways[way] as Callable).call()
		assert_false(_mic.running, way)
		assert_has(_link.log, "cancel", way)
		var starts: int = _mic.starts
		# Still held, and then let go: nothing more comes of it.
		_hold(3)
		_voice.step(DT, false)
		assert_eq(_mic.starts, starts, way)
		assert_does_not_have(_link.log, "finish", way)
		assert_false(_scene.hud._mic_badge.visible, way)


func test_it_stops_by_itself_after_ten_seconds() -> void:
	_ready_to_hear()
	_hold(98)
	assert_true(_mic.running)
	_hold(6)
	assert_false(_mic.running)
	assert_string_contains(_card(), "Too long")
	_voice.step(DT, false)
	assert_does_not_have(_link.log, "finish")


func test_freeing_the_scene_stops_it() -> void:
	_ready_to_hear()
	_hold(5)
	_scene.remove_child(_voice)
	assert_false(_mic.running)
	_voice.free()
	_scene._voice = null


func test_a_touch_and_a_dead_microphone_send_nothing() -> void:
	_ready_to_hear()
	_hold(1)
	_voice.step(DT, false)
	assert_string_contains(_card(), "Hold while you speak")
	_mic.gives = false
	_hold(25)
	assert_false(_mic.running)
	assert_string_contains(_card(), "gives no sound")
	_voice.step(DT, false)
	_mic.works = false
	_hold(1)
	assert_string_contains(_card(), "did not start")
	assert_does_not_have(_link.log, "finish")


func test_an_answer_that_never_comes_or_comes_late_moves_nobody() -> void:
	_load_graph(["Violet Gate"])
	_ready_to_hear()
	_hold(5)
	_voice.step(DT, false)
	for i: int in 145:
		_voice.step(DT, false)
	assert_eq(_voice.state, State.READY)
	assert_string_contains(_card(), "did not answer")
	_link.events = [{"kind": "utterance", "id": _link.id, "state": "heard", "text": "go to violet gate"}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_eq(_scene._sel_node, -1)
	# The headset came off while the words were being worked out.
	_hold(5)
	_voice.step(DT, false)
	_voice._on_presence(false)
	_link.events = [{"kind": "utterance", "id": _link.id, "state": "heard", "text": "go to violet gate"}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_eq(_scene._sel_node, -1)


func test_the_beat_gives_up_the_microphone_and_gets_it_back() -> void:
	_scene._beat._mic_on = true
	_ready_to_hear()
	_hold(3)
	assert_false(_scene._beat._mic_player != null and _scene._beat._mic_player.playing)
	_voice.step(DT, false)
	assert_true(_scene._beat._mic_player.playing)


func test_the_panel_button_counts_as_held_only_while_it_can_be_seen() -> void:
	_ready_to_hear()
	var hud: Node3D = _scene.hud
	hud.show_page("voice")
	await get_tree().process_frame
	assert_false(hud.voice_button_held())
	var at: Vector2 = hud.settings_pages.voice_hold.get_global_rect().get_center()
	var press := InputEventMouseButton.new()
	press.button_index = MOUSE_BUTTON_LEFT
	press.position = at
	press.global_position = at
	press.pressed = true
	hud.settings_pages.voice_hold.get_viewport().push_input(press)
	assert_true(hud.voice_button_held())
	hud.show_page("server")
	assert_false(hud.voice_button_held())


func test_a_server_that_refuses_or_cannot_be_reached() -> void:
	_voice.set_on(true)
	_voice.step(DT, false)
	_link.events = [{"kind": "failed", "problem": '{"kind":"unreachable"}'}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_true(_voice.is_on(), "it tries again")
	for i: int in 25:
		_voice.step(DT, false)
	assert_eq(_link.opened, 2)
	_link.events = [{"kind": "failed", "problem": '{"kind":"http","status":403}'}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_false(_voice.is_on())
	assert_string_contains(_scene.hud.settings_pages.voice_line.text, "may not use voice")


# --- what was said ------------------------------------------------------------------------

func test_a_name_is_gone_to_and_shown_as_heard() -> void:
	_load_graph(["Harbour", "Violet Gate"])
	_ready_to_hear()
	_hear("Go to Violet Gate.")
	assert_eq(_label(_scene._sel_node), "Violet Gate")
	assert_true(_scene._teleport_active or _scene._reduced_motion)
	assert_string_contains(_card(), "Go to Violet Gate.")
	assert_string_contains(_card(), "Going to Violet Gate")
	_hear("Clear selection")
	assert_eq(_scene._sel_node, -1)


func test_several_matches_are_chosen_by_number_or_by_pointing() -> void:
	_load_graph(["Agent Swarm", "Agent Registry", "Harbour"])
	_ready_to_hear()
	_hear("find agent")
	assert_eq(_scene._sel_node, -1, "nobody is moved on a guess")
	assert_true(_scene._radial.visible)
	assert_string_contains(_card(), "2 nodes match")
	var second: String = _voice._choices[1]["label"]
	_hear("Number two.")
	assert_eq(_label(_scene._sel_node), second)
	assert_false(_scene._radial.visible)
	_hear("find agent")
	var first: String = _voice._choices[0]["label"]
	_scene._radial.close()  # as it does before it says what was chosen
	_scene._on_radial_item_selected("voice_choice:0")
	assert_eq(_label(_scene._sel_node), first)
	# The menu put away takes its numbers with it.
	_hear("find agent")
	_scene._radial.close()
	_voice.step(DT, false)
	_hear("one")
	assert_string_contains(_card(), "Nothing done")


func test_a_node_the_user_may_not_see_is_answered_like_one_that_does_not_exist() -> void:
	# The server sends the owner both nodes, and anybody else only the first (ADR-060). A node
	# that has a place but was sent without a name is not given away either.
	_load_graph(["Harbour", ""])
	_ready_to_hear()
	_hear("go to secret plan")
	var hidden: String = _card().get_slice("\n", 1)
	_hear("go to no such thing")
	assert_eq(_card().get_slice("\n", 1), hidden)
	assert_string_contains(hidden, "No node of that name")
	assert_eq(_scene._sel_node, -1)
	_load_graph(["Harbour", "Secret Plan"])
	_hear("go to secret plan")
	assert_eq(_label(_scene._sel_node), "Secret Plan", "its owner finds it")


func test_a_hidden_volume_is_not_searched() -> void:
	_load_graph(["Harbour"])
	_ready_to_hear()
	_scene._volumes[&"knowledge"].request_visible(false)
	_hear("go to harbour")
	assert_eq(_scene._sel_node, -1)


func test_labels_volumes_view_document_and_help() -> void:
	_load_graph(["Harbour"])
	_ready_to_hear()
	var budget: int = _scene._label_budget
	_hear("hide labels")
	assert_eq(_scene._label_budget, 0)
	_hear("show the labels")
	assert_eq(_scene._label_budget, budget)
	_hear("open document")
	assert_string_contains(_card(), "Select a node first")
	_hear("go to harbour")
	_hear("open document")
	assert_string_contains(_card(), "Opening the page of Harbour")
	_hear("switch to ontology")
	assert_eq(_scene._focused_volume, &"ontology")
	_hear("next box")
	assert_ne(_scene._focused_volume, &"ontology")
	_scene._manual_transform = true
	_hear("fit view")
	assert_false(_scene._manual_transform)
	_hear("help")
	assert_string_contains(_card(), "Clear selection")


func test_other_speech_does_nothing_but_say_so() -> void:
	_load_graph(["Harbour"])
	_ready_to_hear()
	watch_signals(_scene.hud)
	for text: String in ["approve it", "spawn a researcher agent", "delete harbour", "mm the the", "don't go to harbour"]:
		_hear(text)
		assert_string_contains(_card(), text)
		assert_string_contains(_card(), "Nothing done")
	assert_eq(_scene._sel_node, -1)
	assert_signal_not_emitted(_scene.hud, "control_pressed")
	assert_signal_not_emitted(_scene.hud, "decision_submitted")


func test_the_real_microphone_and_link_are_quiet_until_asked() -> void:
	var mic: RefCounted = preload("res://scripts/voice_mic.gd").new()
	assert_true(mic.granted(), "only Android asks")
	assert_eq(mic.read().size(), 0)
	var link: RefCounted = VoiceLink.create()
	assert_false(link.open("ws://127.0.0.1:1/ws/speech", ""), "nobody speaks unsigned")
	assert_eq(link.start(48000.0), 0)
	assert_eq(link.poll().size(), 0)


func test_the_card_lies_behind_all_of_its_text() -> void:
	# A name with nowhere to break, as an address or an identifier has.
	_load_graph(["Harbour", "Agent_" + "x".repeat(70), "Agent_" + "y".repeat(70)])
	_ready_to_hear()
	for text: String in ["help", "find harbour", "find agent", "z".repeat(90), "a long sentence that is no command at all and has to be broken over several lines to be read"]:
		_hear(text)
		await get_tree().process_frame
		await get_tree().process_frame
		var card: Node3D = _voice.card
		var back: AABB = card._back.transform * card._back.get_aabb()
		for l: Label3D in [card._title, card._body]:
			var on: AABB = l.transform * l.get_aabb()
			assert_gt(on.size.y, 0.0)
			assert_true(back.position.x <= on.position.x and back.end.x >= on.end.x, "wide enough: %s" % text)
			assert_true(back.position.y <= on.position.y and back.end.y >= on.end.y, "high enough: %s" % text)


# --- attacks on where the audio goes --------------------------------------------------------

func test_a_permission_answered_after_a_move_to_an_open_server_dials_nothing() -> void:
	_mic.allowed = false
	_voice.set_on(true)
	_scene._vc_conn.ws_base = "ws://192.0.2.7:3001"
	_voice.server_changed()
	_mic.answered.emit(true)
	_voice.step(DT, false)
	assert_eq(_link.opened, 0, "nothing is dialled in the clear")
	assert_false(_voice.is_on())
	assert_string_contains(_scene.hud.settings_pages.voice_line.text, "not encrypted")


func test_an_address_that_cannot_be_judged_is_not_trusted() -> void:
	for base: String in ["ws://someone@192.0.2.7:3001", "ws://192.0.2.7:3001/a%20b", "192.0.2.7:3001x"]:
		_voice.turn_off("")
		_scene._vc_conn.ws_base = base
		_voice.set_on(true)
		_voice.step(DT, false)
		assert_false(_voice.is_on(), base)
		assert_eq(_link.opened, 0, base)


# --- the one microphone, and two users of it ------------------------------------------------

# Godot says OK to switching off an input that is already off, and nothing else here does: the
# headless driver can neither start nor stop one. So this also leaves the input switched off.
func _input_was_on() -> bool:
	return AudioServer.set_input_device_active(false) != OK


func test_the_input_stays_on_for_the_whole_press_whoever_else_lets_go_of_it() -> void:
	# The beat's player lets go of the device a moment after it is stopped, not at once.
	var mic: RefCounted = preload("res://scripts/voice_mic.gd").new()
	var _started: bool = mic.start()
	assert_true(_input_was_on())
	mic.read()
	assert_true(_input_was_on(), "taken back while held")
	mic.stop()
	mic.read()
	assert_false(_input_was_on(), "and never after")


func test_the_beat_cannot_take_the_microphone_during_a_press_and_keeps_it_after() -> void:
	_ready_to_hear()
	_hold(3)
	_scene._beat.set_mic_enabled(true)
	var player: AudioStreamPlayer = _scene._beat._mic_player
	assert_true(player == null or not player.playing, "not both at once")
	_voice.step(DT, false)
	assert_true(_scene._beat._mic_player.playing)
	# The press's own release of the device must not leave the beat deaf.
	var _off: bool = _input_was_on()
	_scene._beat._process(DT)
	assert_true(_input_was_on())
	_scene._beat.set_mic_enabled(false)
	_scene._beat._process(DT)
	assert_false(_input_was_on())


# --- a press that the wearer did not end ----------------------------------------------------

func _stick() -> XRControllerTracker:
	var t := XRControllerTracker.new()
	t.name = _scene.right_controller.tracker
	t.set_pose(_scene.right_controller.pose, Transform3D(), Vector3.ZERO, Vector3.ZERO, XRPose.XR_TRACKING_CONFIDENCE_HIGH)
	XRServer.add_tracker(t)
	return t


func test_a_controller_lost_in_mid_press_is_not_a_release() -> void:
	_ready_to_hear()
	var t := _stick()
	t.set_input(&"primary_click", true)
	assert_true(_voice._control_held(), "the stick is the control")
	for i: int in 5:
		_voice.step(DT, _voice._control_held())
	assert_true(_mic.running)
	XRServer.remove_tracker(t)
	_link.log.clear()
	_voice.step(DT, _voice._control_held())
	assert_false(_mic.running)
	assert_has(_link.log, "cancel")
	assert_does_not_have(_link.log, "finish")


func test_hands_and_controllers_changing_over_drops_a_press() -> void:
	_ready_to_hear()
	_hold(5)
	_link.log.clear()
	_scene._on_input_source_changed(true)
	assert_false(_mic.running)
	_voice.step(DT, false)
	assert_does_not_have(_link.log, "finish")
	assert_has(_link.log, "cancel")


func test_leaving_the_whole_scene_while_listening_stops_the_microphone() -> void:
	_scene._beat._mic_on = true
	_ready_to_hear()
	_hold(5)
	remove_child(_scene)
	assert_false(_mic.running)
	assert_has(_link.log, "close")
	add_child(_scene)


# --- a list that is no longer the list -------------------------------------------------------

func test_the_names_on_offer_do_not_outlive_their_server_or_their_menu() -> void:
	_load_graph(["Agent Swarm", "Agent Registry"])
	_ready_to_hear()
	_hear("find agent")
	_voice.server_changed()
	assert_eq(_voice._choices.size(), 0)
	assert_false(_scene._radial.visible)
	_ready_to_hear()
	_hear("find agent")
	# Another menu takes the ring over, as the one of top labels does.
	_scene._radial_node_id = -1
	_scene._radial.open([{"label": "Harbour", "action": "teleport:1"}], Vector3.ZERO)
	_hear("one")
	assert_eq(_scene._sel_node, -1)
	assert_string_contains(_card(), "Nothing done")
	assert_true(_scene._radial.visible, "the other menu is left alone")


func test_a_name_on_offer_that_has_since_been_hidden_is_not_gone_to() -> void:
	_load_graph(["Agent Swarm", "Agent Registry"])
	_ready_to_hear()
	_hear("find agent")
	_scene._volumes[&"knowledge"].request_visible(false)
	_hear("one")
	assert_eq(_scene._sel_node, -1)
	assert_string_contains(_card(), "no longer there")


# --- faults that had passed -------------------------------------------------------------------

func test_the_late_answer_to_one_press_is_not_taken_for_the_next() -> void:
	_load_graph(["Harbour"])
	_ready_to_hear()
	_hold(5)
	_voice.step(DT, false)
	var first: int = _link.id
	_hold(5)
	_voice.step(DT, false)
	_link.events = [{"kind": "utterance", "id": first, "state": "heard", "text": "go to harbour"}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_eq(_scene._sel_node, -1)
	assert_eq(_voice.state, State.RECOGNISING)


func test_giving_up_and_switching_off_tell_the_server() -> void:
	_ready_to_hear()
	_hold(5)
	_voice.step(DT, false)
	_link.log.clear()
	for i: int in 145:
		_voice.step(DT, false)
	assert_has(_link.log, "cancel", "the server need not go on working it out")
	_link.log.clear()
	_voice.set_on(false)
	assert_has(_link.log, "close")


func test_leaving_for_another_server_stops_a_press() -> void:
	_ready_to_hear()
	_hold(5)
	_link.log.clear()
	_scene.use_server()
	assert_false(_mic.running)
	assert_has(_link.log, "cancel")
	assert_has(_link.log, "close")


func test_a_move_to_an_open_server_turns_voice_off_even_while_offline() -> void:
	_ready_to_hear()
	var before: String = OS.get_environment("XR_BACKEND_WS")
	OS.set_environment("XR_BACKEND_WS", "ws://192.0.2.7:3001")
	_scene._vc_conn._connected = false  # so nothing but the move itself can say so
	_scene.use_server()
	OS.set_environment("XR_BACKEND_WS", before)
	assert_false(_voice.is_on())
	assert_string_contains(_scene.hud.settings_pages.voice_line.text, "not encrypted")


func test_an_approval_case_puts_the_card_away_and_drops_the_press() -> void:
	_load_graph(["Harbour"])
	_ready_to_hear()
	assert_false(_voice.card_visible(), "nothing has been said yet")
	_hold(5)
	assert_true(_voice.card_visible())
	_scene.hud.show_case("case-1", "An agent asks")
	_voice.step(DT, true)
	assert_false(_voice.card_visible())
	assert_false(_mic.running)
	assert_has(_link.log, "cancel")
	_voice.step(DT, false)
	assert_does_not_have(_link.log, "finish", "letting go afterwards sends nothing")
	# While it is open a press records nothing and draws nothing; the panel says why.
	var starts: int = _mic.starts
	_hold(5)
	_voice.step(DT, false)
	assert_eq(_mic.starts, starts)
	assert_false(_voice.card_visible())
	assert_string_contains(_scene.hud.settings_pages.voice_line.text, "approval")
	_scene.hud.decisions.put_off()
	_voice.step(DT, false)
	assert_string_contains(_scene.hud.settings_pages.voice_line.text, "Ready")
	_hear("go to harbour")
	assert_true(_voice.card_visible())


# Two wands with both grips closed and the right pad's centre clicked, stepped as in a session: the
# scene and the voice in every frame, the click read from the wand.
func test_talk_held_while_both_grips_move_the_room() -> void:
	_load_graph(["Harbour"])
	_ready_to_hear()
	var wands: Array[XRControllerTracker] = []
	for n: StringName in [&"left_hand", &"right_hand"]:
		var t := XRControllerTracker.new()
		t.name = n
		XRServer.add_tracker(t)
		wands.append(t)
	var at := func(span: float) -> void:
		for h: int in 2:
			wands[h].set_pose(&"aim", Transform3D(Basis(Vector3.RIGHT, 1.2), Vector3(span * (h - 0.5), 1.2, -0.3)),
					Vector3.ZERO, Vector3.ZERO, XRPose.XR_TRACKING_CONFIDENCE_HIGH)
	var frames := func(n: int) -> void:
		for i: int in n:
			_scene._vc_conn._open = false
			_scene._vc_conn._connected = true
			_scene._physics_process(0.02)
			_voice._physics_process(0.02)
	at.call(0.2)
	assert_true(_scene.enter_volume_space(&"knowledge"))
	frames.call(60)
	for t: XRControllerTracker in wands:
		t.set_input(&"grip", 1.0)
	frames.call(2)
	assert_true(_scene._two_hand_active, "precondition")
	wands[1].set_input(&"primary_click", true)
	frames.call(10)
	assert_eq(_voice.state, State.LISTENING, "it listens")
	assert_true(_mic.running)
	at.call(0.5)
	frames.call(20)
	assert_almost_eq(_scene._arrangement.scale.x, 2.5, 0.01, "and the room follows the hands meanwhile")
	assert_eq(_voice.state, State.LISTENING)
	assert_gt(_link.frames, 0)
	var rig: Transform3D = (_scene.get_node("XROrigin3D") as Node3D).transform
	wands[1].set_input(&"primary_click", false)
	frames.call(2)
	assert_eq(_voice.state, State.RECOGNISING)
	assert_has(_link.log, "finish")
	assert_true(_scene._two_hand_active, "letting the pad go is not letting the room go")
	assert_eq((_scene.get_node("XROrigin3D") as Node3D).transform, rig, "nor has the pad moved the wearer")
	_link.events = [{"kind": "utterance", "id": _link.id, "state": "heard", "text": "fit view"}] as Array[Dictionary]
	frames.call(60)
	assert_almost_eq(_scene._arrangement.scale.x, 1.0, 0.001, "what was said is done")
	at.call(0.9)
	frames.call(5)
	assert_almost_eq(_scene._arrangement.scale.x, 1.0, 0.001, "and grips closed since before it undo nothing")
	# The other way round: the talk is held first, and the grips close and open during it.
	for t: XRControllerTracker in wands:
		t.set_input(&"grip", 0.0)
	at.call(0.2)
	frames.call(2)
	wands[1].set_input(&"primary_click", true)
	frames.call(10)
	assert_eq(_voice.state, State.LISTENING)
	for t: XRControllerTracker in wands:
		t.set_input(&"grip", 1.0)
	frames.call(2)
	at.call(0.4)
	frames.call(5)
	assert_almost_eq(_scene._arrangement.scale.x, 2.0, 0.01, "the grips take the room during a talk")
	assert_eq(_voice.state, State.LISTENING, "which goes on")
	for t: XRControllerTracker in wands:
		t.set_input(&"grip", 0.0)
	frames.call(5)
	assert_eq(_voice.state, State.LISTENING, "also when they let go")
	assert_true(_mic.running)
	wands[1].set_input(&"primary_click", false)
	frames.call(2)
	assert_eq(_voice.state, State.RECOGNISING)
	for t: XRControllerTracker in wands:
		XRServer.remove_tracker(t)


func test_nothing_said_before_an_approval_case_moves_anyone_or_shows_over_it() -> void:
	_load_graph(["Agent Swarm", "Agent Registry", "Harbour"])
	_ready_to_hear()
	_hear("find agent")
	assert_true(_scene._radial.visible)
	_scene.hud.show_case("case-1", "An agent asks")
	_voice.step(DT, false)
	assert_false(_voice.card_visible())
	assert_false(_scene._radial.visible, "the names go with their card")
	_scene.hud.decisions.put_off()
	_voice.step(DT, false)
	_hold(5)
	_voice.step(DT, false)
	assert_eq(_voice.state, State.RECOGNISING)
	_scene.hud.show_case("case-2", "Another")
	_link.events = [{"kind": "utterance", "id": _link.id, "state": "heard", "text": "go to harbour"}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_eq(_scene._sel_node, -1)
	assert_false(_voice.card_visible())
	# Nor does a server's refusal draw a card over it.
	_link.events = [{"kind": "refused", "text": "No."}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_false(_voice.card_visible())


# The card is put away on the next step; a press in between must not count either.
func test_no_decision_counts_while_the_voice_card_shows() -> void:
	_ready_to_hear()
	_hold(5)
	_scene.hud.show_case("case-1", "An agent asks")
	assert_true(_voice.card_visible(), "not put away yet")
	assert_string_contains(_scene._decision_blocked(), "voice card")
	_scene.hud.decisions._card_shown_ms = -100000  # long settled
	_scene.hud.decisions._press_decision("approve")
	assert_null(_scene.hud.decisions._confirm.what, "the press armed nothing")
	_voice.step(DT, true)
	assert_false(_voice.card_visible())
	assert_false(_scene._decision_blocked().contains("voice card"))


func test_a_wearer_holding_a_node_is_told_they_were_not_moved() -> void:
	_load_graph(["Harbour", "Agent Swarm", "Agent Registry"])
	_ready_to_hear()
	_scene._grab_id[0] = 2
	_scene._grab_vol[0] = &"knowledge"
	var front: StringName = _scene._focused_volume
	_hear("go to harbour")
	assert_false(_scene._portals.is_transitioning(), "no move was begun")
	assert_false(_scene._teleport_active)
	assert_does_not_have_text("Going to")
	assert_string_contains(_card(), "Let go of the node")
	_hear("find agent")
	_voice.choose(0)
	assert_does_not_have_text("Going to")
	assert_string_contains(_card(), "Let go of the node")
	_hear("switch to ontology")
	assert_eq(_scene._focused_volume, front)
	assert_does_not_have_text("is in front")
	assert_string_contains(_card(), "Let go of the node")
	_scene._grab_id[0] = -1


func assert_does_not_have_text(unwanted: String) -> void:
	assert_false(_card().contains(unwanted), "%s in: %s" % [unwanted, _card()])


func test_a_move_refused_while_the_view_changes_is_not_announced() -> void:
	_load_graph(["Harbour"])
	_ready_to_hear()
	assert_true(_scene._portals.change_in_dark(func() -> void: pass))
	_hear("go to harbour")
	assert_does_not_have_text("Going to")
	assert_string_contains(_card(), "not moved")


func test_a_page_or_view_that_cannot_be_had_is_not_announced() -> void:
	_load_graph(["港口"])
	_ready_to_hear()
	_scene.select_volume_node(&"knowledge", &"visionclaw", 1)
	_hear("open document")
	assert_does_not_have_text("Opening")
	assert_string_contains(_card(), "no page")
	for vid: StringName in _scene._volumes:
		_scene._volumes[vid].request_visible(false)
	_hear("fit view")
	assert_does_not_have_text("is fitted")


# --- Mute --------------------------------------------------------------------------------------

# As the wearer does it: a press on the panel's button when that is not how it stands.
func _mute(on: bool, scene: Node3D = _scene) -> void:
	if scene.hud._muted != on:
		scene.hud._mute.pressed.emit()
	assert_eq(scene.hud._muted, on)


func test_muted_a_press_opens_no_microphone_and_says_where_to_turn_it_on() -> void:
	_ready_to_hear()
	_mute(true)
	_hold(20)
	_voice.step(DT, false)
	assert_eq(_mic.starts, 0)
	assert_false(_mic.running)
	assert_does_not_have(_link.log, "start")
	assert_string_contains(_card(), "× Muted")
	assert_string_contains(_card(), "Press Unmute on the panel")
	_mute(false)
	_hold(3)
	assert_true(_mic.running, "and it hears again once Mute is off")


func test_muting_while_talking_stops_at_once_and_throws_it_away() -> void:
	_ready_to_hear()
	_hold(5)
	assert_true(_mic.running)
	_link.log.clear()
	_mute(true)
	assert_false(_mic.running)
	assert_has(_link.log, "cancel")
	assert_eq(_voice.state, State.READY)
	assert_string_contains(_card(), "× Muted")
	# Still held, unmuted while held, and let go: nothing more comes of that press.
	_hold(3)
	_mute(false)
	_hold(3)
	_voice.step(DT, false)
	assert_eq(_mic.starts, 1)
	assert_does_not_have(_link.log, "finish")


func test_muting_drops_what_is_still_being_recognised() -> void:
	_ready_to_hear()
	_hold(5)
	_voice.step(DT, false)
	assert_eq(_voice.state, State.RECOGNISING)
	_link.log.clear()
	_mute(true)
	assert_has(_link.log, "cancel")
	assert_eq(_voice.state, State.READY)


func test_muting_stops_the_beats_microphone_and_unmuting_does_not_start_it() -> void:
	var beat: Node = _scene._beat
	_scene._on_hud_control("beat_mic:1")
	assert_true(beat._mic_player.playing)
	_mute(true)
	assert_false(beat._mic_player.playing)
	assert_false(beat.mic_on())
	_scene._on_hud_control("beat_mic:1")
	assert_false(beat._mic_player.playing, "nor can it be started")
	assert_false(beat.mic_on())
	assert_string_contains(_scene.hud._notice_text, "muted")
	_mute(false)
	assert_false(beat._mic_player.playing, "unmuting opens no microphone by itself")


func test_muting_while_both_uses_want_the_microphone_leaves_none_running() -> void:
	var beat: Node = _scene._beat
	_scene._on_hud_control("beat_mic:1")
	_ready_to_hear()
	_hold(5)
	_mute(true)
	assert_false(_mic.running)
	assert_false(beat._mic_player.playing, "the beat does not take up what voice let go")


func test_mute_shows_on_every_page_and_in_the_voice_line() -> void:
	_ready_to_hear()
	_mute(true)
	assert_true(_scene.hud._mic_badge.visible)
	assert_eq(_scene.hud._mic_badge.text, "× Muted")
	assert_string_contains(_scene.hud.settings_pages.voice_line.text, "× Muted")
	_mute(false)
	assert_false(_scene.hud._mic_badge.visible)
	assert_string_contains(_scene.hud.settings_pages.voice_line.text, "Ready")


# The answer to the last command stays up to be read, and must not look as if it were heard muted.
func test_a_card_that_is_up_says_when_mute_goes_on_and_off() -> void:
	_ready_to_hear()
	_voice._say("“fit view”", "Fitted.", _voice.VoiceCard.BLUE)
	var before: String = _card()
	_mute(true)
	assert_eq(_card(), before + "\n× Muted")
	_mute(false)
	assert_eq(_card(), before)
	_mute(true)
	_hold(1)
	assert_string_contains(_card(), "Press Unmute")
	_voice.step(DT, false)
	_mute(false)
	assert_eq(_card(), "", "it said how to unmute")


func test_the_help_of_mute_says_where_sound_goes() -> void:
	var help := func() -> String: return str(_scene.hud._mute.get_meta("hint"))
	assert_string_contains(help.call(), "closed")
	_scene._on_hud_control("beat_mic:1")
	assert_string_contains(help.call(), "no sound leaves it")
	_ready_to_hear()
	_hold(5)
	assert_string_contains(help.call(), "graph's server")
	_voice.step(DT, false)
	assert_string_contains(help.call(), "no sound leaves it", "the beat has the microphone again")


func test_on_a_slow_line_the_panel_says_sending_until_all_has_gone() -> void:
	var hud: Node3D = _scene.hud
	_ready_to_hear()
	_hold(5)
	_link.slow = true
	_voice.step(DT, false)
	assert_false(_mic.running)
	assert_eq([hud._mute.state_text(), hud._mic_badge.text], ["▲ Sending", "▲ Sending"])
	assert_string_contains(_card(), "▲ Sending")
	assert_string_contains(str(hud._mute.get_meta("hint")), "on its way")
	_voice.step(DT, false)
	_link.slow = false
	_voice.step(DT, false)
	assert_eq(hud._mute.state_text(), "☐ Mic idle")
	assert_string_contains(str(hud._mute.get_meta("hint")), "nothing is sent")
	assert_string_contains(_card(), "Working it out")


func test_sending_ends_with_a_word_when_the_server_never_answers() -> void:
	_ready_to_hear()
	_hold(5)
	_link.slow = true
	_voice.step(DT, false)
	_voice.step(_voice.ANSWER_MAX_SEC - 1.0, false)
	assert_eq(_scene.hud._mute.state_text(), "▲ Sending")
	_voice.step(1.0, false)
	assert_eq(_link.log.back(), "cancel")
	assert_string_contains(_card(), "did not answer")
	assert_eq(_scene.hud._mute.state_text(), "▲ Sending", "nor is the cancel answered yet")
	_voice.step(_voice.CANCEL_MAX_SEC, false)
	assert_eq(_link.log.back(), "close", "the connection is given up")
	assert_eq(_scene.hud._mute.state_text(), "☐ Mic idle")
	assert_string_contains(_card(), "The server did not answer")
	assert_eq(_voice.state, State.CONNECTING, "and made anew")


# --- a microphone that loses sound --------------------------------------------------------

const LOSING := "The microphone is losing sound. Check its USB connection."


# Holds the control while `seconds` pass by the clock, in 60 reads, and lets go.
func _talk_for(seconds: float, share: float) -> void:
	_mic.every_usec = roundi(seconds / 60.0 * 1.0e6)
	_mic.buffer = 4096
	_mic.share = share
	_hold(60)
	_voice.step(DT, false)


func test_a_microphone_that_gives_all_it_states_is_not_spoken_of() -> void:
	_ready_to_hear()
	_talk_for(2.0, 1.0)
	assert_eq(_voice.state, State.RECOGNISING)
	assert_false(_card().contains("losing"))
	assert_almost_eq(_voice._tally.pace(), 48000.0, 100.0)
	_talk_for(2.0, 0.95)
	assert_false(_card().contains("losing"), "nor one that is a little behind")


func test_a_microphone_that_gives_little_over_half_is_named_on_the_card() -> void:
	_ready_to_hear()
	_talk_for(2.0, 0.57)
	assert_true(_card().contains(LOSING), _card())
	assert_almost_eq(_voice._tally.pace(), 27360.0, 100.0)
	_link.events = [{"kind": "utterance", "id": _link.id, "state": "heard", "text": "Help."}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_true(_card().contains(LOSING), "also when words came back")
	_talk_for(0.5, 1.0)
	assert_eq(_voice.state, State.RECOGNISING)
	assert_false(_card().contains("losing"), "a new press is judged anew")


func test_nothing_said_and_a_failure_name_it_too() -> void:
	_ready_to_hear()
	_talk_for(2.0, 0.57)
	_link.events = [{"kind": "utterance", "id": _link.id, "state": "failed", "text": "Nothing was heard."}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_true(_card().contains("Nothing was heard.\n" + LOSING), _card())


func _lose_and_hear(text: String) -> void:
	_talk_for(2.0, 0.57)
	_link.events = [{"kind": "utterance", "id": _link.id, "state": "heard", "text": text}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_true(_card().contains(LOSING), _card())


func test_only_the_cards_of_the_press_itself_name_it() -> void:
	_load_graph(["Agent Swarm", "Agent Registry"])
	_ready_to_hear()
	_lose_and_hear("find agent")
	_scene._radial.close()
	_scene._on_radial_item_selected("voice_choice:0")
	assert_string_contains(_card(), "Chosen")
	assert_false(_card().contains("losing"), "a name was pointed at")
	_lose_and_hear("Help.")
	_mute(true)
	_hold(3)
	_voice.step(DT, false)
	assert_string_contains(_card(), "Press Unmute on the panel")
	assert_false(_card().contains("losing"), "nothing was recorded")


func test_a_press_that_ends_without_a_card_leaves_no_warning_behind() -> void:
	_ready_to_hear()
	_talk_for(2.0, 0.57)
	_link.events = [{"kind": "refused", "text": "Not here."}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_string_contains(_card(), "Voice is off")
	assert_false(_card().contains("losing"), _card())
	_ready_to_hear()
	_talk_for(2.0, 0.57)
	_link.events = [{"kind": "failed", "problem": "{}"}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_eq(_voice.state, State.CONNECTING)
	_hold(1)
	assert_string_contains(_card(), "Not yet")
	assert_false(_card().contains("losing"), _card())


func test_a_press_that_a_case_ends_leaves_no_warning_behind() -> void:
	_ready_to_hear()
	_talk_for(2.0, 0.57)
	_scene.hud.intervention_panel.visible = true
	_voice.step(DT, false)
	_scene.hud.intervention_panel.visible = false
	_voice.step(DT, false)
	_mute(true)
	_hold(1)
	assert_string_contains(_card(), "Press Unmute on the panel")
	assert_false(_card().contains("losing"), _card())


func test_a_headset_with_its_own_microphone_is_told_of_no_cable() -> void:
	_mic.cable = false
	_ready_to_hear()
	_talk_for(2.0, 0.57)
	assert_true(_card().contains("The microphone is losing sound."))
	assert_false(_card().contains("USB"))


func test_a_picture_that_stands_still_is_not_the_microphones_fault() -> void:
	_ready_to_hear()
	_mic.buffer = 4096
	_mic.every_usec = 33333
	_hold(30)
	# A quarter of a second without a read: the buffer went round and holds the end of it only.
	for i: int in 5:
		_mic.every_usec = 250000
		_hold(1)
		_mic.every_usec = 33333
		_hold(4)
	_voice.step(DT, false)
	assert_eq(_voice.state, State.RECOGNISING)
	assert_false(_card().contains("losing"), _card())
	assert_almost_eq(_voice._tally.pace(), 48000.0, 100.0)


func test_a_short_press_is_not_judged() -> void:
	_ready_to_hear()
	_talk_for(0.9, 0.57)
	assert_eq(_voice.state, State.RECOGNISING)
	assert_false(_card().contains("losing"))


func test_a_microphone_that_falls_silent_during_the_press_is_named() -> void:
	_ready_to_hear()
	_mic.every_usec = 20000
	_mic.buffer = 4096
	_hold(30)
	_mic.gives = false
	_hold(30)
	_voice.step(DT, false)
	assert_true(_card().contains(LOSING))


func test_sound_that_comes_in_pieces_is_counted_whole() -> void:
	# The device hands over 1,024 frames at a time, and nine reads in ten find nothing or one piece.
	var tally: RefCounted = preload("res://scripts/mic_tally.gd").new()
	for start: int in [0, 7000, 14000, 21000]:
		tally.reset()
		var given: int = 0
		for i: int in 100:
			var now: int = start + i * 11111
			var got: int = int(now * 0.048 / 1024.0) * 1024 - given
			given += got
			tally.add(got, now, 48000.0, 4096)
		assert_gt(tally.seconds, 1.0)
		assert_false(tally.is_losing(48000.0), "%d: %d" % [start, tally.pace()])
		assert_almost_eq(tally.pace(), 48000.0, 48000.0 * 0.04)


func test_a_touch_of_the_control_leaves_the_last_sentence_alone() -> void:
	_ready_to_hear()
	_hold(5)
	_voice.step(DT, false)
	var last: int = _link.id
	_link.log.clear()
	_hold(2)
	assert_eq(_link.log, [] as Array[String], "nothing is sent of a touch")
	_link.events = [{"kind": "utterance", "id": last, "state": "heard", "text": "help"}] as Array[Dictionary]
	_hold(1)
	_voice.step(DT, false)
	assert_eq(_link.log, [] as Array[String])
	assert_false(_mic.running)
	assert_eq(_voice.state, State.READY, "the answer that came meanwhile is followed")
	assert_string_contains(_card(), "You can say")


func test_a_touch_says_that_the_last_sentence_goes_on() -> void:
	_ready_to_hear()
	_hold(5)
	_voice.step(DT, false)
	_hold(1)
	_voice.step(DT, false)
	assert_eq(_voice.state, State.RECOGNISING)
	assert_string_contains(_card(), "still being worked out")


func test_a_real_press_replaces_the_last_sentence_and_says_so() -> void:
	_ready_to_hear()
	_hold(5)
	_voice.step(DT, false)
	_hold(6)
	assert_eq(_link.id, 2)
	assert_eq(_link.frames, 6 * 4800, "with its first moments")
	assert_string_contains(_card(), "The last one was dropped")


func test_mute_while_sending_drops_the_rest_and_says_muted() -> void:
	_ready_to_hear()
	_hold(5)
	_link.slow = true
	_voice.step(DT, false)
	_link.log.clear()
	_mute(true)
	_voice.step(DT, false)
	assert_has(_link.log, "cancel")
	assert_eq([_scene.hud._mute.state_text(), _scene.hud._mic_badge.text], ["× Muted", "× Muted"])
	assert_string_contains(_card(), "× Muted")


func test_muted_with_voice_off_the_control_still_does_nothing() -> void:
	_mute(true)
	_hold(5)
	assert_eq(_card(), "", "the wearer has not asked for voice")
	assert_eq(_mic.starts, 0)


func test_a_damaged_settings_file_starts_muted_and_says_so() -> void:
	var file := XrPrefs.of_this_run("mute_damaged.cfg")
	XrPrefs.path_override = file
	if FileAccess.file_exists(file):
		DirAccess.remove_absolute(ProjectSettings.globalize_path(file))
	assert_false(XrPrefs.starts_muted(), "no file yet: the first start")
	assert_false(XrPrefs.mute_is_a_guess())
	for case: Array in [
			# content, muted, and whether the wearer is told that it is a guess
			["[xr]\nhaptics=true", false, false], ["[xr]\n", true, true],
			["[xr]\nmic_muted=true", true, false], ["[xr]\nmic_muted=false", false, false],
			["", true, true], ["[xr]\nhaptics=true\nmic_mu", true, true], ["[xr]\nmic_muted=tr", true, true],
			["[xr]\nmic_muted=0", true, true], ["[xr]\nmic_muted=\"no\"", true, true]]:
		var f := FileAccess.open(file, FileAccess.WRITE)
		f.store_string(case[0])
		f.close()
		assert_eq(XrPrefs.starts_muted(), case[1], case[0])
		assert_eq(XrPrefs.mute_is_a_guess(), case[2], case[0])
	# Godot names the damaged file in the log each time it is read.
	for i: int in 2:
		assert_engine_error("ConfigFile parse error")
	var next: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(next)
	await get_tree().process_frame
	assert_true(next.hud._muted)
	assert_string_contains(next._hud_cue.text, "starts muted")
	XrPrefs.set_flag(XrPrefs.KEY_HAPTICS, true)
	assert_true(XrPrefs.starts_muted(), "and stays so when something else is saved")
	assert_false(XrPrefs.mute_is_a_guess())
	XrPrefs.set_flag(XrPrefs.KEY_MIC_MUTED, false)
	assert_false(XrPrefs.starts_muted(), "until the wearer says otherwise")
	XrPrefs.path_override = ""
	DirAccess.remove_absolute(ProjectSettings.globalize_path(file))
	for conn: Node in next._conns.values():
		conn.close()
	next._presence_client.close()
	next.queue_free()
	await get_tree().process_frame


func test_an_upgrade_that_never_chose_mute_is_neither_muted_nor_told_anything() -> void:
	var file := XrPrefs.of_this_run("mute_never.cfg")
	XrPrefs.path_override = file
	var f := FileAccess.open(file, FileAccess.WRITE)
	f.store_string("[xr]\nhaptics=true")
	f.close()
	var next: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(next)
	await get_tree().process_frame
	assert_false(next.hud._muted)
	assert_false("could not be read" in next.hud._notice_text, next.hud._notice_text)
	assert_false(next._hud_cue != null and "muted" in next._hud_cue.text)
	assert_false(next._beat.mic_on(), "nor does anything open the microphone")
	assert_false(next._voice.is_on())
	assert_false(XrPrefs.has_value(XrPrefs.KEY_MIC_MUTED), "still never chosen")
	XrPrefs.path_override = ""
	DirAccess.remove_absolute(ProjectSettings.globalize_path(file))
	for conn: Node in next._conns.values():
		conn.close()
	next._presence_client.close()
	next.queue_free()
	await get_tree().process_frame


# Each length the file can be cut to, muted and not.
func test_a_settings_file_cut_short_anywhere_never_starts_unmuted_by_mistake() -> void:
	var file := XrPrefs.of_this_run("mute_cut.cfg")
	XrPrefs.path_override = file
	for muted: bool in [true, false]:
		if FileAccess.file_exists(file):
			DirAccess.remove_absolute(file)
		XrPrefs.set_flag(XrPrefs.KEY_HAPTICS, true)
		assert_false(XrPrefs.starts_muted(), "a setting saved on the first day mutes nobody")
		XrPrefs.set_flag(XrPrefs.KEY_MIC_MUTED, muted)
		XrPrefs.set_number(XrPrefs.KEY_DWELL_MS, 500)
		assert_false(FileAccess.file_exists(file + ".new"), "put in its place")
		var whole: String = FileAccess.get_file_as_string(file)
		var said: int = whole.find("mic_muted=%s" % muted) + ("mic_muted=%s" % muted).length()
		assert_gt(said, 20)
		for n: int in whole.length():
			var f := FileAccess.open(file, FileAccess.WRITE)
			f.store_string(whole.left(n))
			f.close()
			# Cut between two lines it is a sound file that never mentions Mute (which no write can
			# leave behind, as the file is replaced whole).
			var left: String = whole.left(n)
			var last: String = left.get_slice("\n", left.count("\n"))
			var sound: bool = "haptics=true" in left and not "mic_muted" in left and last in ["", "haptics=true"]
			if (muted or n < said) and not sound:
				assert_true(XrPrefs.starts_muted(), whole.left(n))
	# Godot names each file it cannot read.
	for e: Object in get_errors():
		if e.contains_text("ConfigFile parse error"):
			e.handled = true
	XrPrefs.path_override = ""
	DirAccess.remove_absolute(file)


func test_every_kind_of_damage_to_the_settings_file_starts_muted() -> void:
	var file := XrPrefs.of_this_run("mute_kinds.cfg")
	XrPrefs.path_override = file
	var whole := "[xr]\n\nmic_muted=false\nhaptics=true\n"
	var kinds := {
		"empty": PackedByteArray(), "zeros": PackedByteArray([0, 0, 0, 0, 0, 0, 0, 0]),
		"noise": PackedByteArray([0xff, 0xfe, 0x5b, 0x91, 0x0a, 0x3d, 0x80]),
		"other text": "not a settings file".to_utf8_buffer(), "only a line end": "\n".to_utf8_buffer(),
		"no section": "mic_muted=false\n".to_utf8_buffer(), "another section": "[xrr]\nmic_muted=false\n".to_utf8_buffer(),
		"the value damaged": whole.replace("false", "fal5e").to_utf8_buffer(),
		"a number": whole.replace("false", "0").to_utf8_buffer(), "a text": whole.replace("false", "\"false\"").to_utf8_buffer(),
		"nothing": whole.replace("mic_muted=false", "mic_muted=").to_utf8_buffer(),
		"null": whole.replace("false", "null").to_utf8_buffer(),
		"a later line damaged": (whole + "dwell_ms=[[").to_utf8_buffer(),
		"zeros after it": whole.to_utf8_buffer() + PackedByteArray([0, 0, 0, 0]) + "x=(".to_utf8_buffer(),
	}
	for kind: String in kinds:
		var f := FileAccess.open(file, FileAccess.WRITE)
		f.store_buffer(kinds[kind])
		f.close()
		assert_true(XrPrefs.starts_muted(), kind)
	for e: Object in get_errors():
		if e.contains_text("ConfigFile parse error") or e.contains_text("Unicode") or e.contains_text("UTF-8"):
			e.handled = true
	XrPrefs.path_override = ""
	DirAccess.remove_absolute(file)


func test_a_write_cut_short_leaves_the_old_settings_whole() -> void:
	var file := XrPrefs.of_this_run("mute_write.cfg")
	XrPrefs.path_override = file
	XrPrefs.set_flag(XrPrefs.KEY_MIC_MUTED, true)
	XrPrefs.set_number(XrPrefs.KEY_DWELL_MS, 500)
	var whole: String = FileAccess.get_file_as_string(file)
	# The power goes while the next one is written.
	var f := FileAccess.open(file + ".new", FileAccess.WRITE)
	f.store_string(whole.left(9))
	f.close()
	assert_eq(FileAccess.get_file_as_string(file), whole)
	assert_true(XrPrefs.starts_muted())
	assert_eq(XrPrefs.set_flag(XrPrefs.KEY_MIC_MUTED, false), OK, "what is left of it is in nobody's way")
	assert_false(XrPrefs.starts_muted())
	# The disk refuses the new file.
	whole = FileAccess.get_file_as_string(file)
	DirAccess.make_dir_absolute(file + ".new")
	assert_ne(XrPrefs.set_flag(XrPrefs.KEY_MIC_MUTED, true), OK, "and the caller is told")
	assert_eq(FileAccess.get_file_as_string(file), whole)
	XrPrefs.path_override = ""
	DirAccess.remove_absolute(file + ".new")
	DirAccess.remove_absolute(file)


func test_the_beat_lets_go_of_the_device_itself() -> void:
	var beat: Node = _scene._beat
	beat.set_mic_enabled(true)
	AudioServer.set_input_device_active(true)
	_scene._set_muted(true)
	assert_false(_input_was_on(), "Mute is off at once, not when the player gets round to it")
	_scene._set_muted(false)
	beat.set_mic_enabled(true)
	AudioServer.set_input_device_active(true)
	beat.yield_mic(true)
	beat.set_mic_enabled(false)
	assert_true(_input_was_on(), "hold to talk has it now")
	beat.yield_mic(false)


func test_mute_is_kept_for_the_next_start() -> void:
	XrPrefs.path_override = XrPrefs.of_this_run("mute_test.cfg")
	_mute(true)
	assert_true(XrPrefs.get_flag(XrPrefs.KEY_MIC_MUTED, false))
	var next: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	add_child(next)
	await get_tree().process_frame
	assert_true(next.hud._muted)
	assert_true(next.hud._mic_badge.visible)
	next._on_hud_control("beat_mic:1")
	assert_false(next._beat.mic_on())
	_mute(false, next)
	assert_false(XrPrefs.get_flag(XrPrefs.KEY_MIC_MUTED, true))
	XrPrefs.path_override = ""
	DirAccess.remove_absolute(XrPrefs.of_this_run("mute_test.cfg"))
	for conn: Node in next._conns.values():
		conn.close()
	next._presence_client.close()
	next.queue_free()
	await get_tree().process_frame


# --- the same words as the panel -------------------------------------------------------------

func test_a_jump_made_by_voice_is_undone_by_voice() -> void:
	_load_graph(["Harbour"])
	_ready_to_hear()
	_hear("go back")
	assert_string_contains(_card(), "nothing to go back to")
	_hear("go to harbour")
	assert_eq(_scene._history.size(), 1)
	for i: int in 200:
		_scene._portals.tick(0.02)
	_hear("go back")
	assert_string_contains(_card(), "Going back")
	assert_eq(_scene._history.size(), 0)


func test_populations_are_shown_and_hidden_and_the_panel_follows() -> void:
	_ready_to_hear()
	_hear("hide ontology")
	assert_string_contains(_card(), "Ontology hidden")
	assert_eq(_scene.hud.show_pages.types["ontology"].state_text(), "☐ Off")
	_hear("show ontology")
	assert_eq(_scene.hud.show_pages.types["ontology"].state_text(), "☑ On")


func test_a_place_is_opened_by_its_name() -> void:
	_ready_to_hear()
	for pair: Array in [["legend", "legend"], ["room", "room"], ["open agents", "agents"]]:
		_hear(pair[0])
		assert_eq(_scene.hud.active_page(), pair[1], pair[0])
	assert_true(_scene._hud_in_view(), "and the panel is in front")


func test_mute_can_be_said_and_only_the_panel_undoes_it() -> void:
	_ready_to_hear()
	_hear("mute")
	assert_true(_scene.hud._muted)
	assert_string_contains(_card(), "× Muted")
	assert_true(VoiceGrammar.parse("unmute", PackedStringArray(), false).is_empty(), "muted, nobody listens for it")


func test_help_opens_the_list_on_the_panel_when_that_is_in_view() -> void:
	_ready_to_hear()
	_scene.summon_hud()
	_hear("help")
	assert_eq(_scene.hud.active_page(), "help")
	for p: PackedStringArray in VoiceGrammar.phrases():
		assert_string_contains(_scene.hud.settings_pages.help_text.text, p[0])


# --- where the card stands ---------------------------------------------------------------------

func test_the_card_never_covers_the_panel() -> void:
	_ready_to_hear()
	_scene.summon_hud()
	_voice._say("A title", "Line\n".repeat(6), Color.WHITE)
	var panel: Node3D = _scene.hud.get_node("HudPanel")
	var bottom: Vector3 = panel.global_transform.affine_inverse() * (_voice.card.global_transform * Vector3(0.0, -_voice.card._height_m, 0.0))
	assert_gt(bottom.y, _scene.HUD_QUAD_H * 0.5, "above its upper edge")
	assert_almost_eq(bottom.z, 0.0, 0.001, "in its plane")


func test_the_card_makes_way_for_what_is_pointed_at_and_stays_there() -> void:
	_ready_to_hear()
	_scene.hud.global_position = Vector3(6.0, 1.0, 6.0)
	_voice._say("A title", "Words", Color.WHITE)
	var card: Node3D = _voice.card
	var none: Array[Transform3D] = []
	card.stand_low(none)
	assert_lt(card.position.y, -0.2, "low in the view")
	var eye: Transform3D = (card.get_parent() as Node3D).global_transform
	var at: Vector3 = card.global_transform * Vector3(0.0, -card._height_m * 0.5, 0.0)
	var rays: Array[Transform3D] = [Transform3D(Basis.IDENTITY, eye.origin).looking_at(at, Vector3.UP)]
	card.stand_low(rays)
	assert_gt(card.position.y - card._height_m, 0.3, "out of the ray's way")
	card.stand_low(none)
	assert_gt(card.position.y, 0.3, "and it does not jump back while it is read")
	card.put_away()
	_voice._say("A title", "Words", Color.WHITE)
	card.stand_low(none)
	assert_lt(card.position.y, -0.2, "the next one starts low again")


func test_the_longest_card_ends_within_the_view() -> void:
	_ready_to_hear()
	_scene.hud.global_position = Vector3(6.0, 1.0, 6.0)
	_voice._say("You can say", _voice.help_text(), Color.WHITE)
	assert_gte(_voice.card.position.y - _voice.card._height_m, _voice.VoiceCard.LOWEST_M - 0.001)


func test_every_card_says_so_while_muted() -> void:
	_ready_to_hear()
	_voice.set_muted(true)
	_voice._say("Something else", "Words", Color.WHITE)
	assert_string_contains(_card(), "× Muted")


# --- spoken replies -----------------------------------------------------------------------

func _speaking_server() -> void:
	_voice.reply.free()
	_voice.reply = Reply.new()
	_voice.add_child(_voice.reply)
	_ready_to_hear()
	_link.events = [{"kind": "ready", "configured": true, "speaks": true}] as Array[Dictionary]
	_voice.step(DT, false)


func test_what_came_of_a_command_is_said_and_nothing_that_was_heard() -> void:
	_speaking_server()
	_load_graph(["Violet Gate"])
	_hear("go to violet gate")
	assert_eq(_link.said, ["Going to Violet Gate."] as Array[String])
	_hear("dim the hologram")
	assert_string_contains(_link.said[1], "not something I know")
	assert_false(_link.said[1].contains("hologram"), "what was heard stands on the card only")


func test_what_is_refused_without_encryption_is_said_too() -> void:
	_scene._vc_conn.ws_base = "ws://192.168.0.2:3001"
	_speaking_server()
	_hear("show memory")
	assert_eq(_link.said, [_voice.NEEDS_ENCRYPTION] as Array[String])


func test_a_reply_is_played_to_its_end() -> void:
	_speaking_server()
	_hear("clear selection")
	var sound := PackedVector2Array([Vector2.ONE, Vector2.ONE])
	_link.events = [{"kind": "spoken", "frames": sound}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_eq(_voice.reply.frames, 2)
	assert_true(_voice.reply.speaking)
	_link.events = [{"kind": "spoken", "frames": PackedVector2Array()}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_false(_voice.reply.speaking)
	assert_does_not_have(_link.log, "hush", "it ended by itself")


func test_a_press_silences_the_reply_before_the_microphone_opens() -> void:
	_speaking_server()
	_hear("clear selection")
	_link.log.clear()
	var open_while_speaking := [false]
	_mic.answered.connect(func(_x: bool) -> void: pass)
	var watch: Node = _voice.reply
	_voice.mic = MicThatLooks.new(watch, open_while_speaking)
	_hold(1)
	assert_true(_voice.mic.running)
	assert_false(open_while_speaking[0], "the microphone would have heard the reply")
	assert_eq(_link.log, ["hush"] as Array[String])


class MicThatLooks:
	extends Mic
	var _reply: Node
	var _seen: Array

	func _init(reply: Node, seen: Array) -> void:
		_reply = reply
		_seen = seen

	func start() -> bool:
		_seen[0] = _reply.is_speaking()
		return super.start()


func test_nothing_is_said_into_a_press_nor_the_beat_while_it_speaks() -> void:
	_speaking_server()
	_scene._beat.on_hud_action("beat_mic:1")
	_hear("clear selection")
	assert_true(_voice.reply.speaking)
	assert_true(_scene._beat._yielded, "the beat's microphone is closed as well")
	_voice.reply.finish()
	_voice.step(DT, false)
	assert_false(_scene._beat._yielded)
	_hold(5)
	_link.said.clear()
	_voice._speak("Too late.")
	assert_eq(_link.said, [] as Array[String])


func test_everything_that_takes_the_wearers_attention_silences_it() -> void:
	var ways: Dictionary = {
		"Mute": func() -> void: _scene._set_muted(true),
		"the switch": func() -> void: _scene._on_hud_control("spoken_replies:0"),
		"voice turned off": func() -> void: _voice.set_on(false),
		"the headset taken off": func() -> void: _voice._on_presence(false),
		"the headset's menu": func() -> void: _scene._set_hands_focus(false); _scene._set_hands_focus(true),
		"the app paused": func() -> void: _scene.propagate_notification(NOTIFICATION_APPLICATION_PAUSED); _scene.propagate_notification(NOTIFICATION_APPLICATION_RESUMED),
		"another server": func() -> void: _voice.server_changed(),
		"voice's own connection lost": func() -> void: _link.events = [{"kind": "closed"}] as Array[Dictionary]; _voice.step(DT, false),
		"an approval case": func() -> void: _scene.hud.intervention_panel.visible = true; _voice.step(DT, false); _scene.hud.intervention_panel.visible = false,
	}
	for way: String in ways:
		_scene._set_muted(false)
		_voice.set_replies(true)
		_voice.turn_off("")
		_voice.step(DT, false)
		_speaking_server()
		_hear("clear selection")
		assert_true(_voice.reply.speaking, way)
		(ways[way] as Callable).call()
		assert_false(_voice.reply.speaking, way)


func test_a_lost_connection_or_voice_turned_off_leaves_nothing_of_the_reply() -> void:
	# Each by itself: on the way to them something else may have silenced it already.
	_speaking_server()
	_hear("clear selection")
	_voice._connection_lost()
	assert_false(_voice.reply.speaking, "the rest would come after the next connection")
	_voice.turn_off("")
	_voice.step(DT, false)
	_speaking_server()
	assert_true(_voice._speaks)
	_voice.turn_off("")
	assert_false(_voice._speaks, "whether it can speak is asked anew")


func test_it_is_silent_when_muted_switched_off_or_the_server_cannot_speak() -> void:
	_speaking_server()
	_voice.set_replies(false)
	_hear("clear selection")
	assert_eq(_link.said, [] as Array[String])
	assert_string_contains(_card(), "Nothing was selected")
	_voice.set_replies(true)
	_hear("mute")
	assert_eq(_link.said, [] as Array[String], "muted by voice, it does not answer aloud")
	_scene._set_muted(false)
	_link.events = [{"kind": "ready", "configured": true}] as Array[Dictionary]
	_voice.step(DT, false)
	_voice._show_state()
	_hear("clear selection")
	assert_eq(_link.said, [] as Array[String])
	assert_true(_scene.hud.settings_pages.spoken.disabled)
	assert_string_contains(_scene.hud.settings_pages.spoken.state_text(), "silent")


func test_the_real_player_plays_what_it_is_given_and_stops() -> void:
	var player: Node = load("res://scripts/voice_reply.gd").new()
	add_child_autofree(player)
	player.begin()
	player.step(0.01)
	assert_null(player._player, "nothing to play yet")
	var second := PackedVector2Array()
	second.resize(24000)
	player.add(second)
	player.step(0.01)
	assert_true(player._player.playing)
	assert_gt(player._held, 0, "no more than the buffer holds is given at once")
	assert_lt(player._held, 24000)
	player.stop()
	assert_false(player.is_speaking())
	assert_false(player._player.playing)
	player.add(second)
	player.step(0.01)
	assert_false(player._player.playing, "sound that comes after is dropped")
	# A reply shorter than what is waited for before the first word.
	player.begin()
	player.add(second.slice(0, 1000))
	player.finish()
	player.step(0.01)
	assert_true(player._player.playing)
	player.step(1.0)
	assert_false(player.is_speaking())
	# And one of which nothing came.
	player.begin()
	player.finish()
	player.step(1.0)
	assert_false(player.is_speaking())


# --- tasks for agents (ADR-2262, decision 11) --------------------------------------------

# An agent as the server announces it.
func _agent(id: int, called: String) -> void:
	var text: PackedByteArray = JSON.stringify({"state": "working", "name": called, "intent": called}).to_utf8_buffer()
	var b := PackedByteArray()
	b.resize(20)
	b.encode_u8(0, 0x23)
	b.encode_u16(1, 1)
	b.encode_u16(3, 15 + text.size())
	b.encode_u32(5, 0x80000000 | id)
	b.encode_u32(14, 1000)
	b.append_array(text)
	_scene._binary_client.ingest(b)
	_scene._reconcile_embodiment()


# A server that passes tasks on, and three agents. The card's clock is the test's.
var _now: int = 0
const KEY := "7e7e9c42a91bfef19fa929e5fda1b72e0ebc1a4c1141673e2794234d86addf4e"

func _task_server() -> void:
	_speaking_server()
	_scene.hud.task._clock_ms = func() -> int: return _now
	_link.events = [{"kind": "ready", "configured": true, "speaks": true, "tasks": true}] as Array[Dictionary]
	_voice.step(DT, false)
	_link.about.clear()
	_agent(7, "Mira")
	_agent(8, "Garden Reader")
	_agent(9, "Garden Writer")
	assert_eq(_scene.work_agents().size(), 3)


func _task_says(answer: Dictionary) -> void:
	var e: Dictionary = {"kind": "task", "id": 0, "state": "", "proposal": "p1", "agent": "Mira",
			"text": "", "board": "", "column": "", "code": "", "message": "", "key": KEY, "again": "", "warning": ""}
	e.merge(answer, true)
	_link.events = [e] as Array[Dictionary]
	_voice.step(DT, false)


# Up to the card. The first half second of it has passed.
func _task_shown(text: String = "tidy the violet notes") -> void:
	_hear("Ask Mira to " + text)
	_task_says({"id": _link.asked.size(), "state": "proposed", "text": text, "board": "Work", "column": "Mira"})
	assert_eq(_voice.tasks.at, _voice.tasks.Step.SHOWN)
	_now += 600


func _task_button(what: String) -> Button:
	return _scene.hud.task.find_child("Task_" + what, true, false)


func test_a_task_is_shown_whole_and_sent_by_a_press_on_send() -> void:
	_task_server()
	_hear("Ask Mira to tidy the violet notes.")
	assert_eq(_link.asked, [{"agent": 7, "text": "tidy the violet notes."}] as Array[Dictionary])
	assert_eq(_link.about, [] as Array[String], "asking confirms nothing")
	_task_says({"id": 1, "state": "proposed", "text": "tidy the violet notes.", "board": "Work", "column": "Mira"})
	var shown: String = _scene.hud.task.text()
	for part: String in ["Ask Mira to\nIts key: npub10elfc…zvjptg\n", "tidy the violet notes.", "board: Work", "column: Mira", "until you press Send"]:
		assert_string_contains(shown, part)
	assert_eq(_link.said[-1], "Ask Mira to tidy the violet notes. Send it?")
	assert_false(_scene.hud._root.visible, "nothing behind the card can be pressed")
	# A press still going on when the card came.
	_now += 499
	_task_button("send").pressed.emit()
	assert_eq(_link.about, [] as Array[String])
	_now += 1
	var send: Button = _task_button("send")
	send.pressed.emit()
	send.pressed.emit()
	assert_eq(_link.about, ["confirm p1"] as Array[String], "pressed twice, sent once")
	assert_eq(_link.signed, [{"agent": "Mira", "text": "tidy the violet notes.", "board": "Work", "column": "Mira",
			"node": 7, "key": KEY}] as Array[Dictionary], "what the card shows, for the agent that was chosen")
	assert_string_contains(_scene.hud.task.text(), "on its way to the server")
	_task_says({"state": "awaiting_signer"})
	assert_string_contains(_scene.hud.task.text(), "Waiting for your signer")
	assert_null(_task_button("send"))
	_task_says({"state": "sent"})
	assert_false(_scene.hud.task.visible)
	assert_true(_scene.hud._root.visible)
	assert_string_contains(_card(), "No agent has picked it up yet")


func test_send_it_sends_and_yes_does_not() -> void:
	_task_server()
	_task_shown()
	_scene.summon_hud()
	for text: String in ["Yes.", "okay", "go to violet gate"]:
		_hear(text)
		assert_eq(_link.about, [] as Array[String], text)
		assert_eq(_voice.tasks.at, _voice.tasks.Step.SHOWN, "the card stays")
	_hear("Yes, send it.")
	assert_eq(_link.about, ["confirm p1"] as Array[String])


func test_without_encryption_no_task_is_asked_for_and_voice_stays_on() -> void:
	_scene._vc_conn.ws_base = "ws://192.168.0.2:3001"
	_task_server()
	# The server answers anything about a task here with a refusal, and that turns voice off.
	_link.events = [{"kind": "ready", "configured": true, "speaks": true, "tasks": true}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_eq(_link.about, [] as Array[String], "nothing about tasks is asked, though the server offers them")
	assert_eq(_voice.state, _voice.State.READY)
	_hear("Ask Mira to tidy the violet notes.")
	assert_string_contains(_card(), _voice.NEEDS_ENCRYPTION)
	assert_eq(_link.asked, [] as Array[Dictionary])
	assert_false(_scene.hud.task.visible)
	assert_true(_voice.is_on())


func test_unencrypted_on_this_device_only_the_press_counts_and_the_card_says_why() -> void:
	_task_server()
	_scene._vc_conn.ws_base = "ws://127.0.0.1:3001"
	_task_shown()
	_scene.summon_hud()
	assert_string_contains(_scene.hud.task.text(), "This connection is not encrypted")
	assert_false(_scene.hud.task.text().contains("or hold to talk"))
	# Whoever is in between can answer anything with these words.
	_hear("Send it.")
	assert_eq(_link.about, [] as Array[String])
	assert_string_contains(_card(), "only a press on the button counts")
	_task_button("send").pressed.emit()
	assert_eq(_link.about, ["confirm p1"] as Array[String])


func test_what_the_card_cannot_show_whole_is_not_sent() -> void:
	_task_server()
	for change: Dictionary in [
			{"text": "tidy\u202e up"}, {"text": "tidy\u200b up"}, {"text": "tidy\u00ad up"}, {"text": "tidy \u05d0\u05d1 up"},
			{"text": "tidy \U0E0041 up"}, {"text": "tidy \uE000 up"}, {"text": "tidy up ".repeat(400)},
			{"board": "Work\nIn the column: Mira"}, {"board": "Wo\u2066rk"}, {"column": ""}, {"key": "k7"}]:
		var e: Dictionary = {"state": "proposed", "text": "tidy up", "board": "Work", "column": "Mira"}.merged(change, true)
		_hear("Ask Mira to wait")
		_voice.tasks._text = e["text"]
		_task_says({"id": _link.asked.size()}.merged(e))
		_now += 600
		assert_true(_scene.hud.task.visible, str(change))
		assert_null(_task_button("send"), str(change))
		assert_string_contains(_scene.hud.task.text(), "Not all of this can be shown here")
		if not change in [{"column": ""}, {"key": "k7"}] and str(change).length() < 60:
			assert_string_contains(_scene.hud.task.text(), "?")
		_scene.summon_hud()
		_hear("Send it.")
		assert_eq(_link.signed, [] as Array[Dictionary], str(change))
		_voice.tasks.drop("")
	# What stands on the card is what counts, not what the server said.
	_task_shown()
	_scene.hud.task._text.text = "something else"
	_task_button("send").pressed.emit()
	assert_eq(_link.signed, [] as Array[Dictionary])


func test_sent_is_said_only_when_the_server_says_it() -> void:
	_task_server()
	_task_shown()
	_task_button("send").pressed.emit()
	_voice.tasks.step(14.0)
	assert_false(_scene.hud.task.text().contains("not known"))
	_voice.tasks.step(2.0)
	assert_string_contains(_scene.hud.task.text(), "It is not known whether this was sent")
	assert_eq(_link.about[-1], "last", "and it is asked again")
	_task_says({"state": "awaiting_signer"})
	assert_eq(_link.said[-1], "Your task has reached the server. It waits for your signer.")
	_task_says({"state": "none", "proposal": ""})
	assert_string_contains(_card(), "no longer knows of your task")


# Send was pressed, and the line dropped before anything was heard of it. It is up again.
func _cut_off_while_sending() -> void:
	_task_server()
	_task_shown()
	_task_button("send").pressed.emit()
	_link.events = [{"kind": "closed"}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_string_contains(_scene.hud.task.text(), "It is not known whether this was sent")
	_link.events = [{"kind": "ready", "configured": true, "speaks": true, "tasks": true}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_eq(_link.about, ["confirm p1", "last"] as Array[String])


func test_a_confirmation_that_never_arrived_is_told_as_not_sent() -> void:
	# The server remembers an earlier task of this headset, or none.
	for last: Dictionary in [{"state": "sent", "proposal": "p0"}, {"state": "kept", "proposal": "p0"},
			{"state": "awaiting_signer", "proposal": "p0"}, {"state": "none", "proposal": ""}]:
		_link.asked.clear()
		_link.about.clear()
		_cut_off_while_sending()
		_task_says(last)
		assert_eq(_link.about[-1], "withdraw p1", "so that it is not sent after all")
		assert_eq(_voice.tasks.at, _voice.tasks.Step.SIGNING, "nothing is claimed yet")
		_task_says({"state": "not_sent", "code": "never_confirmed", "message": "Your confirmation did not get to the server, so nothing was sent. Ask again."})
		assert_false(_scene.hud.task.visible)
		assert_string_contains(_card(), "nothing was sent")
		assert_string_contains(_link.said[-1], "nothing was sent")
		_hear("Ask Mira to wait")
		assert_eq(_link.asked.size(), 2, "the next one is free")
		_voice.tasks.drop("")


func test_a_confirmation_whose_answer_was_lost_is_told_as_under_way() -> void:
	_cut_off_while_sending()
	_task_says({"state": "awaiting_signer"})
	assert_eq(_link.said[-1], "Your task has reached the server. It waits for your signer.")
	assert_string_contains(_scene.hud.task.text(), "Waiting for your signer")
	assert_does_not_have(_link.about, "withdraw p1")
	var said: int = _link.said.size()
	_task_says({"state": "awaiting_signer"})
	assert_eq(_link.said.size(), said, "said once")
	_task_says({"state": "sent"})
	assert_string_contains(_card(), "No agent has picked it up yet")


func test_what_a_restarted_server_forgot_is_not_told_as_not_sent() -> void:
	_cut_off_while_sending()
	_task_says({"state": "none", "proposal": ""})
	_task_says({"state": "not_sent", "code": "task_not_known", "message": "The server no longer knows of your task. Look at the forum's board."})
	assert_string_contains(_card(), "Not known")
	assert_false(_card().contains("Not sent"))
	assert_eq(_voice.tasks.at, _voice.tasks.Step.NONE)


func test_a_name_like_another_is_marked_on_the_card_and_read_out() -> void:
	_task_server()
	_hear("Ask Mira to wait")
	var warning := "Another agent here has a name that looks the same."
	_task_says({"id": 1, "state": "proposed", "text": "wait", "board": "Work", "column": "Mira", "warning": warning})
	assert_string_contains(_scene.hud.task.text(), warning)
	assert_eq(_link.said[-1], "Ask Mira to wait. %s Send it?" % warning)


func test_a_kept_task_of_an_earlier_connection_is_shown_whole_before_it_goes() -> void:
	_task_server()
	_task_says({"state": "kept", "message": "The forum did not answer."})
	_now += 600
	_task_button("send").pressed.emit()
	# Not the one that was asked for.
	_task_says({"id": 900, "state": "proposed", "proposal": "p2", "again": "p9", "text": "delete it", "board": "Work", "column": "Mira"})
	assert_eq(_link.about.slice(-2), ["withdraw p2", "last"] as Array[String])
	_task_says({"state": "kept", "message": "The forum did not answer."})
	_now += 600
	_task_button("send").pressed.emit()
	_task_says({"id": 900, "state": "proposed", "proposal": "p3", "again": "p1", "text": "wait here", "board": "Work", "column": "Mira"})
	assert_string_contains(_scene.hud.task.text(), "wait here")
	_now += 600
	_task_button("send").pressed.emit()
	assert_eq(_link.signed.map(func(s: Dictionary) -> String: return s["text"]), ["wait here"])
	_task_says({"state": "sent"})
	assert_string_contains(_card(), "No agent has picked it up yet")


func test_the_press_that_asked_never_confirms() -> void:
	_task_server()
	_hear("Send it.")
	assert_string_contains(_card(), "no task to send")
	# The card comes up while the wearer is already speaking again.
	_hear("Ask Mira to wait")
	_hold(5)
	_task_says_held({"id": 1, "state": "proposed", "text": "wait", "board": "Work", "column": "Mira"})
	_voice.step(DT, false)
	_link.events = [{"kind": "utterance", "id": _link.id, "state": "heard", "text": "Send it."}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_eq(_link.about, [] as Array[String])
	assert_string_contains(_card(), "Read the task on the panel first")
	_hear("Send it.")
	assert_eq(_link.about, ["confirm p1"] as Array[String])


func _task_says_held(answer: Dictionary) -> void:
	var e: Dictionary = {"kind": "task", "proposal": "p1", "agent": "Mira", "code": "", "message": "", "key": KEY, "again": "", "warning": ""}
	e.merge(answer, true)
	_link.events = [e] as Array[Dictionary]
	_voice.step(DT, true)


func test_an_unclear_agent_is_offered_and_a_strange_one_is_not_there() -> void:
	_task_server()
	_hear("Tell the garden to wait")
	assert_eq(_link.asked, [] as Array[Dictionary])
	assert_string_contains(_card(), "2 agents match")
	_hear("two")
	assert_eq(_link.asked.size(), 1)
	assert_eq(_link.asked[0]["text"], "wait")
	assert_true(_link.asked[0]["agent"] in [8, 9])
	_voice.tasks.drop("")
	_hear("Ask Zebedee to wait")
	assert_string_contains(_card(), "No agent of that name")
	_hear("Ask this agent to wait")
	assert_string_contains(_card(), "Select an agent first")
	assert_eq(_link.asked.size(), 1)
	_scene._selected_agent_id = _scene._embodied[7]
	_hear("Ask this agent to wait")
	assert_eq(_link.asked[1], {"agent": 7, "text": "wait"})


func test_everything_that_takes_the_wearers_attention_drops_the_task() -> void:
	var ways: Dictionary = {
		"Cancel": func() -> void: _task_button("cancel").pressed.emit(),
		"cancel, said": func() -> void: _hear("Cancel."),
		"Mute": func() -> void: _scene._set_muted(true),
		"voice turned off": func() -> void: _voice.set_on(false),
		"the headset taken off": func() -> void: _voice._on_presence(false),
		"the headset's menu": func() -> void: _scene._set_hands_focus(false); _scene._set_hands_focus(true),
		"the app paused": func() -> void: _scene.propagate_notification(NOTIFICATION_APPLICATION_PAUSED); _scene.propagate_notification(NOTIFICATION_APPLICATION_RESUMED),
		"another server": func() -> void: _voice.server_changed(),
		"the connection lost": func() -> void: _link.events = [{"kind": "closed"}] as Array[Dictionary]; _voice.step(DT, false),
		"an approval case": func() -> void: _scene.hud.intervention_panel.visible = true; _voice.step(DT, false); _scene.hud.intervention_panel.visible = false,
		"the connection failing": func() -> void: _link.events = [{"kind": "failed", "problem": "{}"}] as Array[Dictionary]; _voice.step(DT, false),
		"another task": func() -> void: _hear("Ask Mira to wait"); _voice.tasks.drop(""),
		"no answer": func() -> void: _voice.tasks.step(58.0),
	}
	for way: String in ways:
		_scene._set_muted(false)
		_voice.turn_off("")
		_voice.step(DT, false)
		_link.asked.clear()
		_task_server()
		_task_shown()
		(ways[way] as Callable).call()
		assert_eq(_voice.tasks.at, _voice.tasks.Step.NONE, way)
		assert_false(_scene.hud.task.visible, way)
		assert_has(_link.about, "withdraw p1", way)
		assert_does_not_have(_link.about, "confirm p1", way)


func test_a_proposal_that_differs_or_comes_too_late_is_withdrawn() -> void:
	_task_server()
	_hear("Ask Mira to wait")
	_task_says({"id": 1, "state": "proposed", "text": "delete it all"})
	assert_eq(_link.about, ["withdraw p1"] as Array[String])
	assert_false(_scene.hud.task.visible)
	_hear("Ask Mira to wait")
	_voice.tasks.step(26.0)
	assert_string_contains(_card(), "did not answer in time")
	_task_says({"id": 2, "state": "proposed", "proposal": "p2", "text": "wait"})
	assert_eq(_link.about[-1], "withdraw p2")
	assert_false(_scene.hud.task.visible)


func test_a_refusal_is_told_and_a_missing_signer_shows_where_to_pair() -> void:
	_task_server()
	_hear("Ask Mira to wait")
	_task_says({"id": 1, "state": "not_sent", "code": "nobody", "message": "Nobody takes tasks for Mira."})
	assert_string_contains(_card(), "Nobody takes tasks for Mira.")
	assert_false(_scene.hud.task.visible)
	# A server that knows nothing of tasks is asked for none.
	_link.events = [{"kind": "ready", "configured": true}] as Array[Dictionary]
	_voice.step(DT, false)
	_hear("Ask Mira to wait")
	assert_eq(_link.asked.size(), 1)
	assert_string_contains(_card(), "not set up on this server")


func test_what_is_signed_but_not_accepted_is_kept_and_offered_again() -> void:
	_task_server()
	_task_shown()
	_task_button("send").pressed.emit()
	_task_says({"state": "kept", "code": "relay", "message": "The forum did not answer."})
	assert_string_contains(_scene.hud.task.text(), "The forum did not answer.")
	_hear("Ask Mira to do more")
	assert_eq(_link.asked.size(), 1, "one task at a time")
	_now += 600
	_task_button("send").pressed.emit()
	_task_button("send").pressed.emit()
	assert_eq(_link.about, ["confirm p1", "again p1"] as Array[String], "that asks for a new card")
	_task_says({"id": 900, "state": "proposed", "proposal": "p2", "again": "p1", "text": "tidy the violet notes", "board": "Work", "column": "Mira"})
	assert_string_contains(_scene.hud.task.text(), "until you press Send")
	assert_eq(_link.signed.size(), 1, "and sends nothing")
	# Cancel leaves it as it was.
	_now += 600
	_task_button("cancel").pressed.emit()
	assert_eq(_link.about.slice(-2), ["withdraw p2", "last"] as Array[String])
	_task_says({"state": "kept", "message": "The forum did not answer."})
	_now += 600
	_task_button("send").pressed.emit()
	_task_says({"id": 900, "state": "proposed", "proposal": "p3", "again": "p1", "text": "tidy the violet notes", "board": "Work", "column": "Mira"})
	_now += 600
	_task_button("send").pressed.emit()
	assert_eq(_link.about[-1], "confirm p3")
	assert_eq(_link.signed[-1]["node"], 0)
	# Its answer is lost with the connection. The next one is asked how it stands.
	_link.events = [{"kind": "closed"}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_eq(_voice.tasks.at, _voice.tasks.Step.SIGNING)
	assert_string_contains(_scene.hud.task.text(), "It is not known whether this was sent")
	assert_does_not_have(_link.about, "withdraw p1")
	_link.events = [{"kind": "ready", "configured": true, "tasks": true}] as Array[Dictionary]
	_voice.step(DT, false)
	assert_eq(_link.about[-1], "last")
	_task_says({"state": "sent"})
	assert_string_contains(_card(), "No agent has picked it up yet")


func test_dropping_a_half_sent_task_waits_for_its_card_to_go() -> void:
	_task_server()
	_task_shown()
	_task_button("send").pressed.emit()
	_task_says({"state": "not_sent", "code": "too_late", "message": "Too late to drop."})
	assert_eq(_voice.tasks.at, _voice.tasks.Step.SIGNING, "it goes on")
	_task_says({"state": "kept", "code": "forum_refused", "message": "The card is on the board, but the agent was not asked."})
	_now += 600
	_task_button("cancel").pressed.emit()
	assert_eq(_link.about[-1], "withdraw p1")
	assert_string_contains(_scene.hud.task.text(), "your signer is asked once more")
	assert_null(_task_button("send"))
	_task_says({"state": "not_sent", "code": "task_taken_back", "message": "Dropped. Its card is off the board again."})
	assert_false(_scene.hud.task.visible)
	assert_string_contains(_card(), "off the board again")


func test_the_longest_task_stands_whole_on_the_card() -> void:
	_task_server()
	_task_shown("m".repeat(7).insert(7, " ").repeat(50).strip_edges())
	await get_tree().process_frame
	await get_tree().process_frame
	var card: Control = _scene.hud.task
	var line: Label = card._text
	assert_eq(line.get_visible_line_count(), line.get_line_count())
	assert_lte(card.get_combined_minimum_size().y, _scene.hud.hud_control.size.y - 32.0)
	assert_true(_scene.hud.hud_control.get_global_rect().encloses(_task_button("send").get_global_rect()))


func test_a_name_nobody_here_has_is_told_and_not_guessed() -> void:
	_task_server()
	_load_graph(["Violet Gate"])
	_task_shown("read the violet gate page")
	assert_false(_scene.hud.task.text().contains("not in your graph"))
	_voice.tasks.drop("")
	_task_shown("read the vile cape page")
	assert_string_contains(_scene.hud.task.text(), "“vile cape” is not in your graph.")
	assert_string_contains(_scene.hud.task.text(), "read the vile cape page")
	assert_string_contains(_link.said[-1], "“vile cape” is not in your graph.")
