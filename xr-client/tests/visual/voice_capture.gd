extends SceneTree
## Screenshots of hold to talk (ADR-2262) in the real GraphScene: listening, what was heard,
## the choice list, the help, the Headset page and Mute. No headset and no microphone: the samples
## and the server's answers are given here. Run as connection_capture.gd is; output: CAP_OUT.
## CAP_BASE is the server's address, encrypted if it is not given.
const DT := 1.0 / 90.0


class Mic:
	extends "res://scripts/voice_mic.gd"
	func granted() -> bool: return true
	func start() -> bool: return true
	func stop() -> void: pass
	var clock := 0
	var gives := 533
	func rate() -> float: return 48000.0
	func room() -> int: return 4096
	func now_usec() -> int: return clock
	func read() -> PackedVector2Array:
		clock += 11104
		var out := PackedVector2Array()
		out.resize(gives)
		return out


class Link:
	extends RefCounted
	var id: int = 0
	var events: Array[Dictionary] = []
	func open(_url: String, _secret: String) -> bool: return true
	func close() -> void: pass
	func start(_rate: float) -> int:
		id += 1
		return id
	func push(_frames: PackedVector2Array) -> void: pass
	func finish() -> void: pass
	func cancel() -> void: pass
	func poll() -> Array[Dictionary]:
		var out := events
		events = []
		return out


var scene: Node3D
var voice: Node
var link := Link.new()
var out: String = OS.get_environment("CAP_OUT")


func _initialize() -> void:
	call_deferred("capture")


func _step(n: int, held: bool = false) -> void:
	for i: int in n:
		scene._physics_process(DT)
		voice.step(DT, held)
		await process_frame


func _shot(name: String, held: bool = false) -> void:
	await _step(6, held)
	await RenderingServer.frame_post_draw
	root.get_texture().get_image().save_png(out.path_join("%s.png" % name))
	print("VOICE_CAPTURE ", name, " ", voice.card.text() if voice.card != null else "")


func _hear(text: String) -> void:
	await _step(60, true)
	await _step(1)
	link.events = [{"kind": "utterance", "id": link.id, "state": "heard", "text": text}] as Array[Dictionary]
	await _step(1)


func capture() -> void:
	scene = load("res://scenes/GraphScene.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	await process_frame
	scene.set_physics_process(false)
	voice = scene._voice
	voice.set_physics_process(false)
	voice.mic = Mic.new()
	voice.link = link
	scene._vc_conn.close()
	scene._start.settle()
	for l: Node3D in scene._offline_labels.values():
		l.visible = false
	scene._nostr_secret_present = true
	var base: String = OS.get_environment("CAP_BASE")
	scene._vc_conn.ws_base = base if base != "" else "wss://server.local:3001"
	scene._vc_conn._connected = true
	_graph()
	var knowledge: Node3D = scene._volumes[&"knowledge"]
	var eye: XRCamera3D = scene.get_node("XROrigin3D/XRCamera3D")
	eye.current = true
	eye.fov = 70.0
	eye.position = Vector3(0.0, 1.6, 0.0)
	eye.global_position = eye.global_position.lerp(knowledge.global_position, 0.3)
	eye.look_at(knowledge.global_position)
	scene.hud.global_position = Vector3(6.0, 1.0, 6.0)
	await _step(60)
	voice.set_on(true)
	await _step(1)
	link.events = [{"kind": "ready", "configured": true}] as Array[Dictionary]
	await _step(1)
	await _step(30, true)
	await _shot("1-listening", true)
	await _step(1)
	link.events = [{"kind": "utterance", "id": link.id, "state": "heard", "text": "Find gate."}] as Array[Dictionary]
	await _step(2)
	await _shot("2-choice")
	scene._radial.close()
	await _hear("Approve everything.")
	await _shot("3-unknown")
	await _hear("Help.")
	await _shot("4-help")
	voice.mic.gives = 304
	await _step(120, true)
	await _hear("Go to violent gale.")
	await _shot("4b-microphone-losing-sound")
	voice.mic.gives = 533
	await _hear("Go to violet gate.")
	await _step(150)
	await _shot("5-gone-to")
	scene.hud.show_page("voice")
	scene.summon_hud()
	await _shot("6-voice-page")
	scene.hud.show_page("server")
	await _shot("7-server-page")
	scene.hud._mute.pressed.emit()
	await _shot("8-server-page-muted")
	scene.hud.show_page("voice")
	await _shot("9-voice-page-muted")
	scene.hud.global_position = Vector3(6.0, 1.0, 6.0)
	await _step(10, true)
	await _shot("10-pressed-while-muted", true)
	scene.queue_free()
	await process_frame
	quit(0)


func _graph() -> void:
	var names: Array[String] = ["Violet Gate", "North Gate", "The Gate at the End of a Long Harbour Wall", "Gate Keepers", "Floodgates"]
	var b := PackedByteArray([3])
	var nodes: Array = []
	var edges: Array = []
	for i: int in 60:
		var rec := PackedByteArray()
		rec.resize(52)
		rec.encode_u32(0, 0x40000000 | (i + 1))
		var r: float = 0.6 * sqrt(float(i))
		for k: int in 3:
			rec.encode_float(4 + 4 * k, [cos(i * 2.399963) * r, sin(i * 2.399963) * r, sin(i * 1.7) * 2.0][k])
		b.append_array(rec)
		nodes.append({"id": i + 1, "label": names[i] if i < names.size() else "Concept %d" % (i + 1), "type": "page"})
		if i > 0:
			edges.append({"id": "e%d" % i, "source_id": i + 1, "target_id": (i * 7 + 3) % i + 1, "weight": 1.0})
	scene._vc_conn.client.ingest_text(JSON.stringify({"type": "initialGraphLoad", "nodes": nodes, "edges": edges}))
	scene._vc_conn.client.ingest(b)
