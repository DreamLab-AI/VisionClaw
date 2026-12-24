extends Node3D
## Which node each of the others in the room holds or has selected, at a desk or in a headset
## (ADR-2260): a soft shell round the node in the person's colour, and their name over it. Used via
## `preload`, like the other helpers here.
##
## The shell is a little wider than its node and drawn over whatever is in front of it, so that it can be
## found in a crowd. It is clear in the middle, so that its node and the ones behind stay in view. The
## server names only nodes this headset's user may see.
##
## The node whose menu is open here is marked alike, in the panel's own colour: one more ball of the same
## draw call.

const PersonLook := preload("res://scripts/person_look.gd")
const AvatarScript := preload("res://scripts/avatar.gd")
const TextBatch := preload("res://scripts/text_batch.gd")
const XRTheme := preload("res://scripts/xr_theme.gd")

const MAX_MARKS: int = 32
## The ball's radius, as a share of its node's, and the least it is drawn at.
const ROUND: float = 1.2
const LEAST_M: float = 0.012
## How strong the rim is. A held node's mark is stronger than a selected one's.
const SELECTED_ALPHA: float = 0.6
const HELD_ALPHA: float = 0.95
## Each further person on the same node is drawn this much wider, and their name one line higher.
const WIDER: float = 0.25
const LINE_M: float = 0.065
## The ring at the node whose menu is open stands a little clear of the node.
const MENU_WIDER: float = 1.25
## Clear of this headset's own selection label, which is just over the node.
const LIFT_M: float = 0.075

## One entry per person and node: `{node, held, did, name, slot}`.
var marks: Array[Dictionary] = []
## The node whose menu is open, or -1.
var menu_node: int = -1

var _balls: MultiMeshInstance3D = null
var _names: Array[Label3D] = []

const SHELL := """
shader_type spatial;
render_mode unshaded, blend_mix, depth_test_disabled, depth_draw_never, cull_back;

vec3 linear_of(vec3 srgb) {
	return mix(srgb / 12.92, pow((srgb + 0.055) / 1.055, vec3(2.4)), step(vec3(0.04045), srgb));
}

void fragment() {
	// 0 in the middle of the ball as seen, 1 at its outline.
	float out_from_middle = length(cross(NORMAL, VIEW));
	// The colour, then a pale edge: some of the eight are nearly as dark as the scene.
	ALBEDO = linear_of(mix(COLOR.rgb, vec3(0.95, 0.96, 0.98), smoothstep(0.93, 0.96, out_from_middle)));
	ALPHA = COLOR.a * mix(0.06, 1.0, smoothstep(0.72, 0.86, out_from_middle));
}
"""


## The marks for a list from `PresenceClientNode.participants_changed`. A node somebody both holds
## and has selected is marked once, as held.
static func marks_of(people: Array) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	var used: Dictionary = {}
	# The keys of those called each name: with eight colours, two of one name need more.
	var keys: Dictionary = {}
	for p: Dictionary in people:
		keys.get_or_add(name_of(p), {})[str(p.get("did", ""))] = true
	for p: Dictionary in people:
		var held: Array = p.get("held", [])
		var nodes: Array[int] = []
		for id: Variant in held + [p.get("selected", null)]:
			if id != null and not nodes.has(int(id)):
				nodes.append(int(id))
		for i: int in nodes.size():
			if out.size() >= MAX_MARKS:
				return out
			var slot: int = used.get(nodes[i], 0)
			used[nodes[i]] = slot + 1
			var called: String = name_of(p)
			if keys[called].size() > 1:
				called = "%s %s" % [called, str(p["did"]).right(4)]
			out.append({"node": nodes[i], "held": i < held.size(), "did": str(p["did"]), "name": called, "slot": slot})
	return out


## What to call somebody: as their avatar is, and somebody at a desk who gave no name likewise.
static func name_of(person: Dictionary) -> String:
	var did: String = str(person.get("did", ""))
	var given: String = str(person.get("name", ""))
	if given.strip_edges() == "" and person.get("surface", "") == "desk":
		return "Desk user %s" % did.right(4)
	return AvatarScript.shown_name(given, did)


## Everybody else in the room, for the panel's Room place: "Ada, at a desk".
static func names_here(people: Array, own_did: String) -> Array[String]:
	var out: Array[String] = []
	for p: Dictionary in people:
		if own_did == "" or str(p["did"]) != own_did:
			out.append("%s, %s" % [name_of(p), "at a desk" if p.get("surface", "") == "desk" else "in a headset"])
	return out


func show_people(people: Array) -> void:
	marks = marks_of(people)
	if marks.is_empty() and _balls == null:
		return
	_build()
	while _names.size() < marks.size():
		_names.append(_name_label())
	for i: int in _names.size():
		_names[i].visible = false
		if i < marks.size():
			_names[i].text = marks[i]["name"]
			_names[i].outline_modulate = _colour(marks[i])
			_names[i].modulate = ink_on(_colour(marks[i]))
	_count_balls()
	for i: int in marks.size():
		_balls.multimesh.set_instance_color(i, Color(_colour(marks[i]), HELD_ALPHA if marks[i]["held"] else SELECTED_ALPHA))
		_hide_ball(i)


## Marks the node whose menu is open; -1 for none.
func point_out(node: int) -> void:
	if node == menu_node:
		return
	menu_node = node
	_build()
	_count_balls()


func drawn() -> bool:
	return menu_node >= 0 or not marks.is_empty()


# The menu's ball comes after everybody's marks.
func _count_balls() -> void:
	_balls.multimesh.visible_instance_count = marks.size() + int(menu_node >= 0)
	if menu_node >= 0:
		_balls.multimesh.set_instance_color(marks.size(), XRTheme.CYAN)
		_hide_ball(marks.size())


## Every frame: `locate.call(node)` gives `[position in the world, radius the node is drawn at]`, or an
## empty array for a node that is not drawn here.
func follow(locate: Callable) -> void:
	if menu_node >= 0:
		var here: Array = locate.call(menu_node)
		if here.is_empty():
			_hide_ball(marks.size())
		else:
			# Outside the marks of whoever else has this node.
			var others: int = marks.filter(func(m: Dictionary) -> bool: return m["node"] == menu_node).size()
			_balls.multimesh.set_instance_transform(marks.size(),
					Transform3D(Basis.IDENTITY.scaled(Vector3.ONE * menu_radius(here[1], others)), here[0]))
	for i: int in marks.size():
		var place: Array = locate.call(marks[i]["node"])
		_names[i].visible = not place.is_empty()
		if place.is_empty():
			_hide_ball(i)
			continue
		var slot: int = marks[i]["slot"]
		var size: float = ball_radius(place[1], slot)
		_balls.multimesh.set_instance_transform(i, Transform3D(Basis.IDENTITY.scaled(Vector3.ONE * size), place[0]))
		_names[i].position = place[0] + Vector3.UP * (ball_radius(place[1], 0) + LIFT_M + LINE_M * slot)


static func menu_radius(node_radius: float, others: int) -> float:
	return ball_radius(node_radius, others) * MENU_WIDER


static func ball_radius(node_radius: float, slot: int) -> float:
	return maxf(LEAST_M, node_radius * ROUND) * (1.0 + WIDER * slot)


func _hide_ball(i: int) -> void:
	_balls.multimesh.set_instance_transform(i, Transform3D(Basis.IDENTITY.scaled(Vector3.ONE * 1.0e-4), Vector3.ZERO))


## Light or dark lettering, whichever reads better over `colour`.
static func ink_on(colour: Color) -> Color:
	return PersonLook.DARK if colour.get_luminance() > 0.45 else PersonLook.PALE


func _colour(mark: Dictionary) -> Color:
	return PersonLook.COLOURS[PersonLook.of_key(mark["did"]).x]


func _build() -> void:
	if _balls != null:
		return
	var mesh := SphereMesh.new()
	mesh.radius = 1.0
	mesh.height = 2.0
	mesh.radial_segments = 32
	mesh.rings = 16
	var shell := Shader.new()
	shell.code = SHELL
	var mat := ShaderMaterial.new()
	mat.shader = shell
	mesh.material = mat
	var mm := MultiMesh.new()
	mm.transform_format = MultiMesh.TRANSFORM_3D
	mm.use_colors = true
	mm.mesh = mesh
	mm.instance_count = MAX_MARKS + 1
	mm.visible_instance_count = 0
	_balls = MultiMeshInstance3D.new()
	_balls.name = "Balls"
	_balls.multimesh = mm
	_balls.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(_balls)


func _name_label() -> Label3D:
	var label := Label3D.new()
	label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	label.pixel_size = 0.0012
	label.font_size = 40
	label.outline_size = 12
	label.no_depth_test = true
	label.visible = false
	label.add_to_group(TextBatch.GROUP)
	add_child(label)
	return label
