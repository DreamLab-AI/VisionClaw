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
const Avatar := preload("res://scripts/avatar.gd")
const AgentAvatar := preload("res://scripts/agent_avatar.gd")
const PEOPLE := &"people_bodies"
const AGENTS := &"agent_bodies"
## Agents whose frames one call can draw (AGENTS in agent_frame_common.gdshaderinc). The farthest beyond
## that keep the core and lose the frame.
const MAX_FRAMES := 128
## Above this a part is solid.
const SOLID := 0.99
## The widest a headset sees from straight ahead, to the corner of the view: 65 degrees.
const SIGHT_COS := 0.4226
const SIGHT_SIN := 0.9063
## How far a person reaches from their head, hands too, an agent from its
## middle, and one with a gaze cone.
const PERSON_M := 0.9
const AGENT_M := 0.25
const CONE_M := 0.65

var _parts := {}                        # part -> Part
# The same by what they are, the solid and then the faded, for the work of every frame.
var _heads: Array[Part] = []
var _bodies: Array[Part] = []
var _left_hands: Array[Part] = []
var _right_hands: Array[Part] = []
var _cores: Array[Part] = []
var _pointers: Array[Part] = []
var _struts: Array[Part] = []
var _hoops: Array[Part] = []
var _floor_rings: Part = null
var _voice_dots: Part = null
var _glows: Part = null
var _gaze_cones: Part = null
var _each_frame: Array[Part] = []       # all but the struts and hoops
var _from := Vector3.ZERO               # the wearer's eye
var _ahead := Vector3.ZERO              # and where it looks; zero with no camera
var _seen: Array[AgentAvatar] = []      # agents to draw this frame
var _faint: Array[AgentAvatar] = []     # those of them that are faded
var _roles := PackedStringArray()       # what the struts were last laid out for, an entry a frame
var _faded := PackedByteArray()
var _places := PackedVector4Array()
var _tints := PackedColorArray()
var _frames: Array[ShaderMaterial] = [] # of the solid frames and hoops, and of the faded


## One MultiMesh, with what each of its instances was last set to. Only those that changed are set
## again: that is most of the time this takes, and a MultiMesh nobody touched is not sent.
class Part:
	const STEP := 8                     # room is made for this many more at a time

	var view: MultiMeshInstance3D = null
	var ats: Array[Transform3D] = []
	var inks := PackedColorArray()
	var marks := PackedColorArray()     # custom data, where the part has any
	var count: int = 0                  # how many are drawn
	var _next: int = 0
	var _set: int = 0                   # the first so many have been set since room was made
	var _marked: bool = false

	func _init(parent: Node3D, part: String, mesh: Mesh, material: Material, custom: bool) -> void:
		_marked = custom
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

	func add(at: Transform3D, ink: Color, mark := Color(0.0, 0.0, 0.0, 0.0)) -> void:
		var i: int = _next
		_next += 1
		if i >= _set:
			if i >= ats.size():
				_make_room()
			_set = _next
		elif ats[i] == at:
			if inks[i] != ink or marks[i] != mark:
				_dye(i, ink, mark)
			return
		ats[i] = at
		view.multimesh.set_instance_transform(i, at)
		if inks[i] != ink or marks[i] != mark or _set == _next:
			_dye(i, ink, mark)

	func _dye(i: int, ink: Color, mark: Color) -> void:
		inks[i] = ink
		marks[i] = mark
		view.multimesh.set_instance_color(i, ink)
		if _marked:
			view.multimesh.set_instance_custom_data(i, mark)

	# More room empties the MultiMesh, so what it held is set again.
	func _make_room() -> void:
		var had: int = ats.size()
		ats.resize(had + STEP)
		inks.resize(had + STEP)
		marks.resize(had + STEP)
		view.multimesh.instance_count = had + STEP
		for i: int in had:
			view.multimesh.set_instance_transform(i, ats[i])
			_dye(i, inks[i], marks[i])

	func send() -> void:
		if _next != count:
			count = _next
			view.multimesh.visible_instance_count = count
			view.visible = count > 0
		_next = 0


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
		_heads.append(_add("Heads" + suffix, PersonLook.head_mesh(), person[faded], true))
		_bodies.append(_add("Bodies" + suffix, PersonLook.body_mesh(), person[faded], true))
		_left_hands.append(_add("LeftHands" + suffix, PersonLook.hand_mesh(true), person[faded], true))
		_right_hands.append(_add("RightHands" + suffix, PersonLook.hand_mesh(false), person[faded], true))
	var ring := TorusMesh.new()
	ring.inner_radius = 0.24
	ring.outer_radius = 0.27
	ring.rings = 32
	ring.ring_segments = 6
	_floor_rings = _add("FloorRings", ring, _flat(false), false)
	var dot := SphereMesh.new()
	dot.radius = 0.03
	dot.height = 0.06
	dot.radial_segments = 8
	dot.rings = 4
	_voice_dots = _add("VoiceDots", _without_slivers(dot), _flat(false), false)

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
		_cores.append(_add("Cores" + suffix, ball, _shaded("agent_core_faded" if faded == 1 else "agent_core"), true))
		var frame: ShaderMaterial = _shaded("agent_frame_faded" if faded == 1 else "agent_frame")
		_frames.append(frame)
		_struts.append(_add("Frames" + suffix, BoxMesh.new(), frame, true))
		_hoops.append(_add("Hoops" + suffix, hoop, frame, true))
		_pointers.append(_add("Pointers" + suffix, _without_slivers(pointer), _flat(faded == 1), false))
	_glows = _add("Glows", ball, preload("res://materials/node_halo.tres"), true)
	var cone := CylinderMesh.new()
	cone.top_radius = 0.28
	cone.bottom_radius = 0.04
	cone.height = 0.6
	cone.radial_segments = 20
	cone.rings = 0
	cone.cap_top = false
	cone.cap_bottom = false
	_gaze_cones = _add("GazeCones", cone, preload("res://materials/gaze_cone.tres"), false)
	_each_frame = [_floor_rings, _voice_dots, _glows, _gaze_cones]
	for pair: Array[Part] in [_heads, _bodies, _left_hands, _right_hands, _cores, _pointers]:
		_each_frame.append_array(pair)


func _add(part: String, mesh: Mesh, material: Material, custom: bool) -> Part:
	_parts[part] = Part.new(self, part, mesh, material, custom)
	return _parts[part]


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
		n += int(part.count > 0)
	return n


## How many of `part` were drawn last frame, solid and faded.
func count(part: String) -> int:
	var n: int = 0
	for name: String in [part, part + "Faded"]:
		if _parts.has(name):
			n += (_parts[name] as Part).count
	return n


func _process(_delta: float) -> void:
	var eye: Camera3D = get_viewport().get_camera_3d()
	_from = eye.global_position if eye != null else Vector3.ZERO
	_ahead = -eye.global_basis.z.normalized() if eye != null else Vector3.ZERO
	for av: Avatar in get_tree().get_nodes_in_group(PEOPLE):
		if av.is_visible_in_tree() and _in_sight(av.head_position(), PERSON_M):
			_add_person(av)
	_add_agents()
	for part: Part in _each_frame:
		part.send()


# Whether a body of `radius` about `at` may be in view. A MultiMesh is drawn whole or not at
# all, so those beside and behind the wearer would cost their triangles.
func _in_sight(at: Vector3, radius: float) -> bool:
	var to: Vector3 = at - _from
	var along: float = to.dot(_ahead)
	var across: float = sqrt(maxf(to.length_squared() - along * along, 0.0))
	# How far it is outside the cone that the view fits in.
	return across * SIGHT_COS - along * SIGHT_SIN < radius or _ahead == Vector3.ZERO


func _add_person(av: Avatar) -> void:
	var solidity: float = av.solidity()
	var look: Vector2i = av.look()
	var ink: Color = PersonLook.COLOURS[look.x]
	if av.near_ring.visible:
		_floor_rings.add(av.near_ring.global_transform, ink)
	if av.voice_indicator.visible:
		_voice_dots.add(av.voice_indicator.global_transform, Color.WHITE)
	if solidity <= 0.0:
		return
	var faded: int = int(solidity < 1.0)
	var mark := Color(look.y, 0.0, 0.0)
	ink.a = solidity
	_heads[faded].add(av.head.global_transform, ink, mark)
	_bodies[faded].add(av.body.global_transform, ink, mark)
	if av.left_hand.visible:
		_left_hands[faded].add(av.left_hand.global_transform, ink, mark)
	if av.right_hand.visible:
		_right_hands[faded].add(av.right_hand.global_transform, ink, mark)


func _add_agents() -> void:
	_seen.clear()
	_faint.clear()
	for agent: AgentAvatar in get_tree().get_nodes_in_group(AGENTS):
		if agent.is_visible_in_tree() and agent.alpha() > 0.0 \
				and _in_sight(agent.global_position, CONE_M if agent.gaze_cone.visible else AGENT_M):
			_seen.append(agent)
	# Both keep the order of the tree, in which everybody keeps their instance.
	_add_frames(_seen if _seen.size() <= MAX_FRAMES else _nearest())
	for agent: AgentAvatar in _seen:
		if agent.alpha() < SOLID:
			_faint.append(agent)
		else:
			_add_agent(agent, 0)
	# Faded bodies are drawn in the order they come, so the farthest comes first.
	if _faint.size() > 1:
		_faint.sort_custom(_farther)
	for agent: AgentAvatar in _faint:
		_add_agent(agent, 1)


func _nearest() -> Array[AgentAvatar]:
	var agents: Array[AgentAvatar] = _seen.duplicate()
	agents.sort_custom(_farther)
	return agents.slice(-MAX_FRAMES)


func _farther(a: AgentAvatar, b: AgentAvatar) -> bool:
	return _from.distance_squared_to(a.global_position) > _from.distance_squared_to(b.global_position)


func _add_agent(agent: AgentAvatar, faded: int) -> void:
	var alpha: float = agent.alpha()
	var at := Transform3D(Basis.from_scale(Vector3.ONE * agent.body_scale()), agent.global_position)
	if agent.core.visible:
		var core: Transform3D = at * agent.core.transform
		var ink: Color = agent.core_colour()
		ink.a = alpha
		_cores[faded].add(core, ink, Color(agent.core_glow(), 0.0, 0.0))
		# The glow of its rim is white, and all of it is there however faded the core.
		_glows.add(core, Color.WHITE)
	if agent.pointer.visible:
		var accent: Color = agent.accent()
		accent.a = alpha
		_pointers[faded].add(at * agent.pointer.transform, accent)
	if agent.gaze_cone.visible:
		_gaze_cones.add(at * agent.gaze_cone.transform, Color(1.0, 1.0, 1.0, alpha))


# The struts are laid out again only when somebody comes, goes, fades or takes another role. What
# moves is one shader entry an agent.
func _add_frames(agents: Array[AgentAvatar]) -> void:
	var slot: int = 0
	var laid: bool = true
	var moved: bool = false
	var low := Vector3.INF
	var high := -Vector3.INF
	for agent: AgentAvatar in agents:
		if not agent.role_frame.visible:
			continue
		var at: Vector3 = agent.global_position
		var alpha: float = agent.alpha()
		var place := Vector4(at.x, at.y, at.z, agent.body_scale())
		var tint := Color(agent.accent(), alpha)
		if _places[slot] != place or _tints[slot] != tint:
			_places[slot] = place
			_tints[slot] = tint
			moved = true
		low = low.min(at)
		high = high.max(at)
		var faded: int = int(alpha < SOLID)
		if slot >= _roles.size():
			_roles.append(agent.role())
			_faded.append(faded)
			laid = false
		elif _roles[slot] != agent.role() or _faded[slot] != faded:
			_roles[slot] = agent.role()
			_faded[slot] = faded
			laid = false
		slot += 1
	if slot < _roles.size():
		_roles.resize(slot)
		_faded.resize(slot)
		laid = false
	if not laid:
		_lay_struts()
	if slot > 0 and (moved or not laid):
		var box := AABB(low, high - low).grow(AGENT_M)
		for part: Part in _struts + _hoops:
			# The shader places the struts, so their own box says nothing.
			part.view.custom_aabb = box
		for frame: ShaderMaterial in _frames:
			frame.set_shader_parameter("places", _places)
			frame.set_shader_parameter("tints", _tints)


func _lay_struts() -> void:
	for slot: int in _roles.size():
		var faded: int = _faded[slot]
		var whose := Color(slot, 0.0, 0.0)
		for strut: Transform3D in AgentRole.struts(_roles[slot]):
			_struts[faded].add(strut, Color.WHITE, whose)
		for ring: Transform3D in AgentRole.hoops(_roles[slot]):
			_hoops[faded].add(ring, Color.WHITE, whose)
	for part: Part in _struts + _hoops:
		part.send()
