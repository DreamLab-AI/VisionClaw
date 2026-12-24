extends MultiMeshInstance3D
## Used via `const HeldView := preload("res://scripts/held_view.gd")`.

## Draws both of the wearer's hands and both aim rays in one draw call; as things of their own
## they were four of the frame's fifty (perf/shipping_scene.gd). Every bone and every ray is one
## instance of one capsule.
##
## Drawn after the panels, which skip the depth test and would paint over them. The depth test
## stays on, so nodes in front hide a ray and a panel cuts it off where it lands
## (XRTheme.lay_over).

const XRTheme := preload("res://scripts/xr_theme.gd")
const BONES := 23
const RAY_THICK_M := 0.003              # half the thickness
## Floats per instance: a 3 x 4 transform and a colour.
const STRIDE := 16

var _bones: Array[PackedFloat32Array] = [PackedFloat32Array(), PackedFloat32Array()]
var _rays: Array[PackedFloat32Array] = [PackedFloat32Array(), PackedFloat32Array()]
var _changed: bool = false


func _init() -> void:
	name = "HeldView"
	cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var capsule := CapsuleMesh.new()
	capsule.radius = 1.0
	capsule.height = 2.0
	capsule.radial_segments = 6
	capsule.rings = 1
	var mat := ShaderMaterial.new()
	mat.shader = preload("res://materials/held_view.gdshader")
	mat.render_priority = XRTheme.HAND_PRIORITY
	capsule.material = mat
	multimesh = MultiMesh.new()
	multimesh.transform_format = MultiMesh.TRANSFORM_3D
	multimesh.use_colors = true
	multimesh.mesh = capsule
	# It follows the wearer, so it is always in view.
	custom_aabb = AABB(Vector3.ONE * -1000.0, Vector3.ONE * 2000.0)


## `bones` are BONES transforms of twelve floats each (HandGestures.bones), in this node's space.
func show_hand(hand: int, bones: PackedFloat32Array, colour: Color) -> void:
	var out := PackedFloat32Array()
	var ink := PackedFloat32Array([colour.r, colour.g, colour.b, 1.0])
	for at: int in range(0, bones.size(), 12):
		out.append_array(bones.slice(at, at + 12))
		out.append_array(ink)
	_bones[hand] = out
	_changed = true


func hide_hand(hand: int) -> void:
	_changed = _changed or not _bones[hand].is_empty()
	_bones[hand] = PackedFloat32Array()


func hand_shown(hand: int) -> bool:
	return not _bones[hand].is_empty()


## A ray `length` metres along -Z of `from`, which is in this node's space.
func show_ray(hand: int, from: Transform3D, length: float, colour: Color) -> void:
	var b: Basis = from.basis.orthonormalized()
	var x: Vector3 = b.x * RAY_THICK_M
	var y: Vector3 = b.z * length * 0.5
	var z: Vector3 = b.y * -RAY_THICK_M
	var o: Vector3 = from.origin - b.z * length * 0.5
	_rays[hand] = PackedFloat32Array([x.x, y.x, z.x, o.x, x.y, y.y, z.y, o.y, x.z, y.z, z.z, o.z,
		colour.r, colour.g, colour.b, 0.0])
	_changed = true


func hide_ray(hand: int) -> void:
	_changed = _changed or not _rays[hand].is_empty()
	_rays[hand] = PackedFloat32Array()


func ray_shown(hand: int) -> bool:
	return not _rays[hand].is_empty()


func draw_calls() -> int:
	return int(hand_shown(0) or hand_shown(1) or ray_shown(0) or ray_shown(1))


## Sends what has changed to the renderer.
func flush() -> void:
	if not _changed:
		return
	_changed = false
	var all: PackedFloat32Array = _bones[0] + _bones[1] + _rays[0] + _rays[1]
	var count: int = all.size() / STRIDE
	if multimesh.instance_count != count:
		multimesh.instance_count = count
	if count > 0:
		multimesh.buffer = all
