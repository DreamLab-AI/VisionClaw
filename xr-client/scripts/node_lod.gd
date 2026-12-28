extends RefCounted

## Node-mesh LOD wiring (PRD-008 §6: ≤ 100k triangles, ≤ 50 draw calls).
##
## Rust (`lod::split_node_tiers`, via BinaryProtocolClient.build_node_buffer_lod)
## keeps the full gem mesh for the nearest NEAR_CAP nodes within NEAR_RADIUS_M
## and returns every other drawn node as a far-tier instance. This script only
## builds the far-tier MultiMesh (one triangle with node_impostor.gdshader) and
## assigns buffers. Shared by GraphScene and perf/benchmark.gd so the benchmark
## measures the production path.

const IMPOSTOR_SHADER := preload("res://materials/node_impostor.gdshader")
const RIBBON_SHADER := preload("res://materials/edge_ribbon.gdshader")
## Near-field cylinder cap: 96 × 32 = 3 072 triangles (rust lod::DEFAULT_NEAR_EDGE_CAP).
const NEAR_EDGE_CAP: int = 96
## Edge midpoint radius for cylinders, world metres (same as the node gem tier).
const NEAR_EDGE_RADIUS_M: float = 1.0
## edge_flow uniforms the ribbon mirrors from the live cylinder material, so the
## comfort settings (reduced motion → pulse off, low cost → dimmer) reach both.
const EDGE_FLOW_PARAMS: Array[String] = ["flow_color", "base_alpha", "pulse_speed", "pulse_width",
	"pulse_energy", "pulse_gain", "subclass_dash_gap", "subclass_dash_freq", "subclass_dim",
	"untyped_dim", "subclass_color", "inferred_color", "inferred_dash_gap", "inferred_dash_freq",
	"inferred_dim", "breathe_period", "breathe_depth"]
## Gem-tier cap: 80 × (288 sphere + 2 halo quad) = 23 200 triangles
## (rust lod::DEFAULT_NEAR_CAP; sized with edges + hulls for ≥ 3 % headroom).
const NEAR_CAP: int = 80
## Gem-tier radius in world metres (rust lod::DEFAULT_NEAR_RADIUS_M).
const NEAR_RADIUS_M: float = 1.0
const STRIDE: int = 20


## A MultiMeshInstance3D for the impostor tier: same 20-float instance layout as
## NodesMulti (transform + colour + custom), impostor material.
static func make_impostor_instance(node_name: String = "NodesImpostorMulti") -> MultiMeshInstance3D:
	var mm := MultiMesh.new()
	mm.transform_format = MultiMesh.TRANSFORM_3D
	mm.use_colors = true
	mm.use_custom_data = true
	mm.mesh = disc_mesh()
	var inst := MultiMeshInstance3D.new()
	inst.name = node_name
	inst.multimesh = mm
	inst.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var mat := ShaderMaterial.new()
	mat.shader = IMPOSTOR_SHADER
	inst.material_override = mat
	return inst


## One triangle around a disc of diameter 1, for shaders that draw the disc and discard the rest:
## half a quad's triangles for the same picture. UV is a 1×1 quad's, going on past its edges
## (rust memory_cloud.rs SPRITE_TRIANGLE_UV).
static func disc_mesh() -> ArrayMesh:
	var uvs := PackedVector2Array([Vector2(0.5, -0.5), Vector2(-0.3660254, 1.0), Vector2(1.3660254, 1.0)])
	var verts := PackedVector3Array()
	for uv: Vector2 in uvs:
		verts.append(Vector3(uv.x - 0.5, 0.5 - uv.y, 0.0))
	var arrays: Array = []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = verts
	arrays[Mesh.ARRAY_NORMAL] = PackedVector3Array([Vector3.BACK, Vector3.BACK, Vector3.BACK])
	arrays[Mesh.ARRAY_TEX_UV] = uvs
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh


## Assign a packed 20-float buffer to a MultiMesh instance, resizing it first.
static func assign(inst: MultiMeshInstance3D, buf: PackedFloat32Array) -> int:
	if inst == null or inst.multimesh == null:
		return 0
	var mm: MultiMesh = inst.multimesh
	var count: int = buf.size() / STRIDE
	if mm.instance_count != count:
		mm.instance_count = count
	if count > 0:
		mm.buffer = buf
	return count


## `assign` for any instance stride (edges and beams use 16, Invariant 3).
static func assign_stride(inst: MultiMeshInstance3D, buf: PackedFloat32Array, stride: int) -> int:
	if inst == null or inst.multimesh == null or stride <= 0:
		return 0
	var mm: MultiMesh = inst.multimesh
	var count: int = buf.size() / stride
	if mm.instance_count != count:
		mm.instance_count = count
	if count > 0:
		mm.buffer = buf
	return count


## A MultiMeshInstance3D for the far edge tier: a 1×1 quad per edge with the
## ribbon shader, 16-float instances (12 transform + 4 custom), like EdgesMulti.
static func make_ribbon_instance(node_name: String = "EdgesRibbonMulti") -> MultiMeshInstance3D:
	var quad := QuadMesh.new()
	quad.size = Vector2(1.0, 1.0)
	var mm := MultiMesh.new()
	mm.transform_format = MultiMesh.TRANSFORM_3D
	mm.use_custom_data = true
	mm.mesh = quad
	var inst := MultiMeshInstance3D.new()
	inst.name = node_name
	inst.multimesh = mm
	inst.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var mat := ShaderMaterial.new()
	mat.shader = RIBBON_SHADER
	inst.material_override = mat
	# Sorted by where it stands, not by where its box happens to lie: the halo and beam layers
	# share that place and their sorting offset then draws them after the links.
	inst.sorting_use_aabb_center = false
	return inst


## Copy the edge_flow uniforms from the cylinder material to the ribbon material.
static func sync_edge_params(src: Material, dst: Material) -> void:
	var a := src as ShaderMaterial
	var b := dst as ShaderMaterial
	if a == null or b == null:
		return
	for p: String in EDGE_FLOW_PARAMS:
		var v: Variant = a.get_shader_parameter(p)
		if v != null and b.get_shader_parameter(p) != v:
			b.set_shader_parameter(p, v)


## Set true on the halo template while low-cost visuals are on: no halo layer is drawn.
const HALOS_OFF := &"halos_off"


## Fill the halo quad layer with one instance per full-mesh node: the gem tier
## (`near`) followed by the labelled/faded nodes (`faded`, whose COLOR.a fades
## the halo with the sphere). Same 20-float layout as the node buffer.
static func assign_halo(inst: MultiMeshInstance3D, near: PackedFloat32Array, faded: PackedFloat32Array) -> int:
	if faded.is_empty():
		return assign(inst, near)
	var both := near.duplicate()
	both.append_array(faded)
	return assign(inst, both)
