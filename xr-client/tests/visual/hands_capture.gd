extends SceneTree
## Screenshots of bare hands in the real GraphScene (ADR-2242), from synthetic joints and a
## small synthetic graph, with no headset and no server.
## Run with a display and --rendering-driver opengl3 --xr-mode off; output: CAP_OUT.
const FakeHand := preload("res://tests/fixtures/fake_hand.gd")
const DT := 1.0 / 90.0

var scene: Node3D
var cam: XRCamera3D
var hands: Array = []
var out: String = OS.get_environment("CAP_OUT")
var head := Transform3D(Basis.IDENTITY, Vector3(0.0, 1.6, 0.0))


func _initialize() -> void:
	call_deferred("capture")


func _step(n: int) -> void:
	for i: int in n:
		scene._vc_conn._open = false
		scene._vc_conn._connected = true
		scene._physics_process(DT)


func _shot(name: String) -> void:
	for i: int in 4:
		await process_frame
	await RenderingServer.frame_post_draw
	root.get_texture().get_image().save_png(out.path_join("%s.png" % name))
	print("HANDS_CAPTURE ", name)


func capture() -> void:
	scene = load("res://scenes/GraphScene.tscn").instantiate()
	root.add_child(scene)
	current_scene = scene
	await process_frame
	scene.set_physics_process(false)
	scene._start.settle()
	cam = scene.get_node("XROrigin3D/XRCamera3D")
	cam.current = true
	cam.fov = 80.0
	cam.transform = head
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
	scene._vc_conn.client.ingest(b)
	_step(40)

	# Before: no hands; the panel where a controller's Menu hold puts it.
	scene.summon_hud()
	scene.hud.show_page("help")
	_step(2)
	await _shot("1-controllers-panel-help")

	hands = [FakeHand.new(0), FakeHand.new(1)]
	var far := Vector3(0.0, 1.9, -6.0)
	hands[0].point_at("open", far + Vector3(-1.2, 0.0, 0.0), head)
	hands[1].point_at("open", far + Vector3(0.8, 0.0, 0.0), head)
	_step(30)
	scene.hud.global_position = Vector3(6.0, 1.0, 6.0)
	_step(2)
	await _shot("2-hands-replace-controllers")
	hands[1].point_at("pinch", far + Vector3(0.8, 0.0, 0.0), head)
	hands[0].point_at("fist", far + Vector3(-1.2, 0.0, 0.0), head)
	_step(20)
	await _shot("3-pinch-and-fist")
	hands[1].point_at("open", far, head)
	hands[0].palm_to_face("open", head)
	_step(50)
	await _shot("4-palm-hint")
	_step(40)
	hands[0].lose()
	hands[1].point_at("open", scene.hud.get_node("HudPanel").global_position + Vector3(0.1, 0.05, 0.0), head)
	_step(30)
	await _shot("5-panel-in-reach-help")
	var panel: Node3D = scene.hud.get_node("HudPanel")
	var n: Vector3 = panel.global_basis.z.normalized()
	for d: float in [0.08, 0.06, 0.04, 0.02, 0.0]:
		hands[1].finger_at(panel.global_transform * Vector3(0.3, -0.2, 0.0) + n * d, -n)
		_step(6)
	await _shot("6-finger-on-panel")
	scene.hud.global_position = Vector3(6.0, 1.0, 6.0)
	hands[1].point_at("open", Vector3(0.6, 0.0, -1.8), head)
	_step(30)
	hands[1].point_at("pinch", Vector3(0.6, 0.0, -1.8), head)
	_step(60)
	cam.transform = head * Transform3D(Basis(Vector3.RIGHT, deg_to_rad(-25.0)), Vector3.ZERO)
	await _shot("7-teleport-marker")
	for h: RefCounted in hands:
		h.remove()
	scene.queue_free()
	await process_frame
	quit(0)
