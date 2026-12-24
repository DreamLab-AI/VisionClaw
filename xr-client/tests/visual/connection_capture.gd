extends SceneTree
## Screenshots of the connection panel and of the room behind the graph (ADR-2246), in the
## real GraphScene against encrypted servers made here. No headset. Run with a display and
## --rendering-driver opengl3 --xr-mode off; output: CAP_OUT. The `room-*` images keep their
## alpha: lay them (premultiplied) over a photograph to see what passthrough would show.
const TlsServer := preload("res://tests/fixtures/tls_server.gd")
const HeadsetConfig := preload("res://scripts/headset_config.gd")
const NetTrust := preload("res://scripts/net_trust.gd")
const DT := 1.0 / 90.0

var scene: Node3D
var server: RefCounted
var out: String = OS.get_environment("CAP_OUT")


func _initialize() -> void:
	call_deferred("capture")


func _step(n: int) -> void:
	for i: int in n:
		scene._physics_process(DT)
		server.poll()
		await process_frame


func _shot(name: String) -> void:
	await _step(6)
	await RenderingServer.frame_post_draw
	root.get_texture().get_image().save_png(out.path_join("%s.png" % name))
	print("CONNECTION_CAPTURE ", name, " ", _panel().screen)


func _panel() -> PanelContainer:
	return scene._guide.panel


func _until(screen: String) -> void:
	for i: int in 900:
		await _step(1)
		if _panel().screen == screen:
			return
	push_error("no screen " + screen)


func capture() -> void:
	server = TlsServer.new()
	var base: String = "wss://localhost:%d" % server.port()
	HeadsetConfig.chosen = {"XR_BACKEND_WS": base}
	scene = load("res://scenes/GraphScene.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	await process_frame
	scene.set_physics_process(false)
	var cam: XRCamera3D = scene.get_node("XROrigin3D/XRCamera3D")
	cam.current = true
	cam.fov = 60.0
	cam.transform = Transform3D(Basis.IDENTITY, Vector3(0.0, 1.6, 0.0))
	scene.summon_hud()
	await _until("first_use")
	await _shot("2-first-trust")
	scene._guide._on_trusted(_panel().problem)
	await _until("")
	server.new_certificate()
	server.drop()
	await _until("changed")
	await _shot("3-certificate-changed")
	_panel().show_replacement(_panel().problem)
	await _shot("3b-certificate-replace")
	_panel().show_first_use(_panel().problem.merged({"damaged": true}))
	await _shot("2b-first-trust-record-damaged")
	_panel().dismiss()
	NetTrust.add_recent({"ws": "wss://visionclaw.example.org", "http": "", "codescape": ""})
	NetTrust.add_recent({"ws": "wss://server.local:3001", "http": "", "codescape": ""})
	scene._guide.ask_address()
	_panel()._set_typed("https://server.local:3001")
	await _shot("1-address")
	_panel()._set_typed("https://a-very-long-name-for-a-server.on-a-long-network-name.example.internal:3001/visionclaw")
	await _shot("1c-address-long")
	_panel()._set_typed("http://192.0.2.7:3001")
	_panel()._submit()
	await _shot("1b-address-not-encrypted")
	_panel().show_approval("server.local:3001", ServerTrust.short_npub(scene._nostr_auth.pubkey_hex()), ServerTrust.npub(scene._nostr_auth.pubkey_hex()))
	await _shot("4-needs-approval")
	var w: PackedStringArray = scene._guide.words({"kind": "unreachable", "authority": "server.local:3001"})
	_panel().show_problem(w[0], w[1])
	await _shot("5-unreachable")
	scene._guide._close()
	scene.hud._show_tab("session")
	await _shot("6-session-page")
	scene.hud._show_tab("headset")
	await _shot("7-headset-page")
	await _room()
	scene.queue_free()
	server.stop()
	await process_frame
	quit(0)


func _room() -> void:
	scene._vc_conn.close()
	scene._start.settle()
	var b := PackedByteArray([3])
	for i: int in 60:
		var rec := PackedByteArray()
		rec.resize(52)
		rec.encode_u32(0, 0x40000000 | (i + 1))
		var a: float = i * 2.399963
		var r: float = 0.6 * sqrt(float(i))
		for k: int in 3:
			rec.encode_float(4 + 4 * k, [cos(a) * r, sin(a) * r, sin(i * 1.7) * 2.0][k])
		b.append_array(rec)
	var nodes: Array = []
	var edges: Array = []
	for i: int in 60:
		nodes.append({"id": i + 1, "label": "Concept %d" % (i + 1), "type": "page"})
		if i > 0:
			edges.append({"id": "e%d" % i, "source_id": i + 1, "target_id": (i * 7 + 3) % i + 1, "weight": 1.0})
	scene._vc_conn.client.ingest_text(JSON.stringify({"type": "initialGraphLoad", "nodes": nodes, "edges": edges}))
	scene._vc_conn.client.ingest(b)
	scene.hud.global_position = Vector3(6.0, 1.0, 6.0)
	scene._vc_conn._connected = true
	var knowledge: Node3D = scene._volumes[&"knowledge"] if scene._volumes.has(&"knowledge") else scene._volumes.values()[0]
	var eye: Camera3D = scene._find_xr_camera()
	eye.global_position = eye.global_position.lerp(knowledge.global_position, 0.45)
	eye.look_at(knowledge.global_position)
	await _step(60)
	await _shot("8-room-off")
	scene._room.clear_scene(true)
	await _shot("room-graph")
	scene.summon_hud()
	await _shot("room-panel")
	scene._room.clear_scene(false)
