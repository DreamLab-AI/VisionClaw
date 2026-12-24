extends Node3D
## Used via `const CrowdView := preload("res://scripts/crowd_view.gd")`.

## Draws the bodies of all the people and agents, with one MultiMesh for each part: heads,
## bodies, hands, voice dots and the rings on the floor; agents' cores, glows, frames, pointers
## and gaze cones. As things of their own a person was four draw calls and an agent as many, so five
## people and ten agents took more than the whole frame's fifty (perf/shipping_scene.gd).
##
## The bodies stay with the code that moves them. avatar.gd and agent_avatar.gd keep a plain
## node for each part and join a group, and this reads where the parts are after everything has
## moved.
##
## Faded parts (a resting agent, somebody too close) cannot share a call with solid ones: they
## must neither hide what is behind them nor be sorted as solid. So most parts have a second
## MultiMesh for them, which costs nothing while it is empty.

const AgentRole := preload("res://scripts/agent_role.gd")
const PersonLook := preload("res://scripts/person_look.gd")
const PEOPLE := &"people_bodies"
const AGENTS := &"agent_bodies"
## Agents whose frames one call can draw (AGENTS in agent_frame_common.gdshaderinc). The farthest beyond
## that keep the core and lose the frame.
const MAX_FRAMES := 128
const FRAME_PARTS: Array[String] = ["Frames", "FramesFaded", "Hoops", "HoopsFaded"]
## Above this a part is solid.
const SOLID := 0.99
## The widest a headset sees from straight ahead, to the corner of the view: 65 degrees.
const SIGHT_RAD := 1.134
## How far a person reaches from their head, hands too, an agent from its
## middle, and one with a gaze cone.
const PERSON_M := 0.9
const AGENT_M := 0.25
const CONE_M := 0.65

var _parts := {}                        # part -> Part
var _eye: Camera3D = null
var _framed: Array = []                 # what the struts were last laid out for
var _places := PackedVector4Array()
var _tints := PackedColorArray()


## One MultiMesh and what goes into it this frame.
class Part:
	var view: MultiMeshInstance3D = null
	var floats := PackedFloat32Array()

	func _init(parent: Node3D, part: String, mesh: Mesh, material: Material, custom: bool) -> void:
		view = MultiMeshInstance3D.new()
		view.name = part
		view.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		view.material_override = material
		view.multimesh = MultiMesh.new()
		view.multimesh.transform_format = MultiMesh.TRANSFORM_3D
		view.multimesh.use_colors = true
		view.multimesh.use_custom_data = custom
		view.multimesh.mesh = mesh
		view.visible = false
		parent.add_child(view)

	func add(at: Transform3D, colour: Color, custom: Variant = null) -> void:
		var b: Basis = at.basis
		var o: Vector3 = at.origin
		floats.append_array([b.x.x, b.y.x, b.z.x, o.x, b.x.y, b.y.y, b.z.y, o.y, b.x.z, b.y.z, b.z.z, o.z,
			colour.r, colour.g, colour.b, colour.a])
		if custom != null:
			var c: Color = custom
			floats.append_array([c.r, c.g, c.b, c.a])

	func send() -> void:
		var count: int = floats.size() / (20 if view.multimesh.use_custom_data else 16)
		if view.multimesh.instance_count != count:
			view.multimesh.instance_count = count
		if count > 0:
			view.multimesh.buffer = floats
		view.visible = count > 0
		floats.clear()


func _init() -> void:
	name = "CrowdView"
	# After everything that moves a body this frame, and before the texts over them.
	process_priority = 990
	top_level = true
	_places.resize(MAX_FRAMES)
	_tints.resize(MAX_FRAMES)


func _ready() -> void:
	var person: Array[Material] = [_shaded("person"), _shaded("person_faded")]
	for faded: int in 2:
		var suffix: String = "Faded" if faded == 1 else ""
		_add("Heads" + suffix, PersonLook.head_mesh(), person[faded], true)
		_add("Bodies" + suffix, PersonLook.body_mesh(), person[faded], true)
		_add("LeftHands" + suffix, PersonLook.hand_mesh(true), person[faded], true)
		_add("RightHands" + suffix, PersonLook.hand_mesh(false), person[faded], true)
	var ring := TorusMesh.new()
	ring.inner_radius = 0.24
	ring.outer_radius = 0.27
	ring.rings = 32
	ring.ring_segments = 6
	_add("FloorRings", ring, _flat(false), false)
	var dot := SphereMesh.new()
	dot.radius = 0.03
	dot.height = 0.06
	dot.radial_segments = 8
	dot.rings = 4
	_add("VoiceDots", _without_slivers(dot), _flat(false), false)

	var core := SphereMesh.new()
	core.radius = 0.14
	core.height = 0.28
	core.radial_segments = 12
	core.rings = 6
	var pointer := CylinderMesh.new()
	pointer.top_radius = 0.0
	pointer.bottom_radius = 0.022
	pointer.height = 0.09
	pointer.radial_segments = 8
	pointer.rings = 0
	var hoop: ArrayMesh = AgentRole.hoop_mesh()
	var ball: ArrayMesh = _without_slivers(core)
	for faded: int in 2:
		var suffix: String = "Faded" if faded == 1 else ""
		_add("Cores" + suffix, ball, _shaded("agent_core_faded" if faded == 1 else "agent_core"), true)
		var frame: ShaderMaterial = _shaded("agent_frame_faded" if faded == 1 else "agent_frame")
		_add("Frames" + suffix, BoxMesh.new(), frame, true)
		_add("Hoops" + suffix, hoop, frame, true)
		_add("Pointers" + suffix, _without_slivers(pointer), _flat(faded == 1), false)
	_add("Glows", ball, preload("res://materials/node_halo.tres"), true)
	var cone := CylinderMesh.new()
	cone.top_radius = 0.28
	cone.bottom_radius = 0.04
	cone.height = 0.6
	cone.radial_segments = 20
	cone.rings = 0
	cone.cap_top = false
	cone.cap_bottom = false
	_add("GazeCones", cone, preload("res://materials/gaze_cone.tres"), false)


func _add(part: String, mesh: Mesh, material: Material, custom: bool) -> void:
	_parts[part] = Part.new(self, part, mesh, material, custom)


# `mesh` less its triangles without area, which a sphere has at its poles and a cone at its tip.
static func _without_slivers(mesh: PrimitiveMesh) -> ArrayMesh:
	var arrays: Array = mesh.get_mesh_arrays()
	var points: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var all: PackedInt32Array = arrays[Mesh.ARRAY_INDEX]
	var kept := PackedInt32Array()
	for i: int in range(0, all.size(), 3):
		var a: Vector3 = points[all[i]]
		if (points[all[i + 1]] - a).cross(points[all[i + 2]] - a).length() > 1.0e-7:
			kept.append_array(all.slice(i, i + 3))
	arrays[Mesh.ARRAY_INDEX] = kept
	var out := ArrayMesh.new()
	out.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return out


static func _shaded(shader: String) -> ShaderMaterial:
	var mat := ShaderMaterial.new()
	mat.shader = load("res://materials/%s.gdshader" % shader)
	return mat


# One plain colour, the instance's own.
static func _flat(faded: bool) -> StandardMaterial3D:
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.vertex_color_use_as_albedo = true
	mat.vertex_color_is_srgb = true
	if faded:
		mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	return mat


## What the bodies in view cost, for the frame budget.
func draw_calls() -> int:
	var n: int = 0
	for part: Part in _parts.values():
		n += int(part.view.visible)
	return n


## How many of `part` were drawn last frame, solid and faded.
func count(part: String) -> int:
	var n: int = 0
	for name: String in [part, part + "Faded"]:
		if _parts.has(name):
			n += (_parts[name] as Part).view.multimesh.instance_count
	return n


func _process(_delta: float) -> void:
	_eye = get_viewport().get_camera_3d()
	for av: Node3D in get_tree().get_nodes_in_group(PEOPLE):
		if av.is_visible_in_tree() and _in_sight(av.head_position(), PERSON_M):
			_add_person(av)
	_add_agents()
	for part: Part in _parts.values():
		if not String(part.view.name) in FRAME_PARTS:
			part.send()


# Whether a body of `radius` about `at` may be in view. A MultiMesh is drawn whole or not at
# all, so those beside and behind the wearer would cost their triangles.
func _in_sight(at: Vector3, radius: float) -> bool:
	if _eye == null:
		return true
	var to: Vector3 = at - _eye.global_position
	var far: float = to.length()
	return far <= radius or (-_eye.global_basis.z).angle_to(to) - asin(radius / far) < SIGHT_RAD


func _add_person(av: Node3D) -> void:
	var solidity: float = av.solidity()
	var look: Vector2i = av.look()
	var ink: Color = PersonLook.COLOURS[look.x]
	if av.near_ring.visible:
		_parts["FloorRings"].add(av.near_ring.global_transform, ink)
	if av.voice_indicator.visible:
		_parts["VoiceDots"].add(av.voice_indicator.global_transform, Color.WHITE)
	if solidity <= 0.0:
		return
	var suffix: String = "" if solidity >= 1.0 else "Faded"
	ink.a = solidity
	_parts["Heads" + suffix].add(av.head.global_transform, ink, Color(look.y, 0.0, 0.0))
	_parts["Bodies" + suffix].add(av.body.global_transform, ink, Color(look.y, 0.0, 0.0))
	if av.left_hand.visible:
		_parts["LeftHands" + suffix].add(av.left_hand.global_transform, ink, Color(look.y, 0.0, 0.0))
	if av.right_hand.visible:
		_parts["RightHands" + suffix].add(av.right_hand.global_transform, ink, Color(look.y, 0.0, 0.0))


func _add_agents() -> void:
	var agents: Array[Node3D] = []
	for agent: Node3D in get_tree().get_nodes_in_group(AGENTS):
		if agent.is_visible_in_tree() and agent.alpha() > 0.0 and _in_sight(agent.global_position, CONE_M if agent.gaze_cone.visible else AGENT_M):
			agents.append(agent)
	var from: Vector3 = _eye.global_position if _eye != null else Vector3.ZERO
	var farther := func(a: Node3D, b: Node3D) -> bool:
		return from.distance_squared_to(a.global_position) > from.distance_squared_to(b.global_position)
	if agents.size() > MAX_FRAMES:
		agents.sort_custom(farther)
	_add_frames(agents.slice(-MAX_FRAMES))
	# Faded bodies are drawn in the order they come, so the farthest comes first.
	agents.sort_custom(farther)
	for agent: Node3D in agents:
		var alpha: float = agent.alpha()
		var suffix: String = "Faded" if alpha < SOLID else ""
		var at := _place_of(agent)
		if agent.core.visible:
			var core: Transform3D = at * agent.core.transform
			var ink: Color = agent.core_colour()
			ink.a = alpha
			_parts["Cores" + suffix].add(core, ink, Color(agent.core_glow(), 0.0, 0.0))
			# The glow of its rim is white, and all of it is there however faded the core.
			_parts["Glows"].add(core, Color.WHITE, Color(0.0, 0.0, 0.0, 0.0))
		if agent.pointer.visible:
			var accent: Color = AgentRole.color_of(agent.role())
			accent.a = alpha
			_parts["Pointers" + suffix].add(at * agent.pointer.transform, accent)
		if agent.gaze_cone.visible:
			_parts["GazeCones"].add(at * agent.gaze_cone.transform, Color(1.0, 1.0, 1.0, alpha))


static func _place_of(agent: Node3D) -> Transform3D:
	return Transform3D(Basis.from_scale(Vector3.ONE * agent.body_scale()), agent.global_position)


# In the order of the tree, which stays while they move about.
func _add_frames(agents: Array[Node3D]) -> void:
	var framed: Array = []
	var box := AABB()
	for agent: Node3D in agents:
		if not agent.role_frame.visible:
			continue
		var slot: int = framed.size() / 2
		var at: Vector3 = agent.global_position
		_places[slot] = Vector4(at.x, at.y, at.z, agent.body_scale())
		_tints[slot] = Color(AgentRole.color_of(agent.role()), agent.alpha())
		framed.append(agent.role())
		framed.append("Faded" if agent.alpha() < SOLID else "")
		var one := AABB(at - Vector3.ONE * 0.25, Vector3.ONE * 0.5)
		box = one if slot == 0 else box.merge(one)
	_send_frames(framed, box)


# The struts are laid out again only when somebody comes, goes, fades or takes another role. What
# moves is one shader entry an agent.
func _send_frames(framed: Array, box: AABB) -> void:
	if framed != _framed:
		_framed = framed
		for slot: int in framed.size() / 2:
			var suffix: String = framed[slot * 2 + 1]
			var role: String = framed[slot * 2]
			for strut: Transform3D in AgentRole.struts(role):
				_parts["Frames" + suffix].add(strut, Color.WHITE, Color(slot, 0.0, 0.0))
			for ring: Transform3D in AgentRole.hoops(role):
				_parts["Hoops" + suffix].add(ring, Color.WHITE, Color(slot, 0.0, 0.0))
		for part: String in FRAME_PARTS:
			_parts[part].send()
	for part: String in FRAME_PARTS:
		var view: MultiMeshInstance3D = _parts[part].view
		if view.visible:
			# The shader places the struts, so their own box says nothing.
			view.custom_aabb = box
			view.material_override.set_shader_parameter("places", _places)
			view.material_override.set_shader_parameter("tints", _tints)
