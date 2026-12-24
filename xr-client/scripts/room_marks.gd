extends Node3D
## Which node each of the others in the room holds or has selected, at a desk or in a headset
## (ADR-2260): a soft ball round the node in the person's colour, and their name over it. Used via
## `preload`, like the other helpers here.
##
## The ball is wider than its node and drawn over whatever is in front of it, so that it can be found in
## a crowd. The server names only nodes this headset's user may see.

const PersonLook := preload("res://scripts/person_look.gd")
const AvatarScript := preload("res://scripts/avatar.gd")

const MAX_MARKS: int = 32
## The ball's radius, as a share of its node's, and the least it is drawn at.
const ROUND: float = 1.4
const LEAST_M: float = 0.012
## A held node's mark is stronger than a selected one's.
const SELECTED_ALPHA: float = 0.35
const HELD_ALPHA: float = 0.55
## Each further person on the same node is drawn this much wider, and their name one line higher.
const WIDER: float = 0.25
const LINE_M: float = 0.046
## Clear of this headset's own selection label, which is just over the node.
const LIFT_M: float = 0.075

## One entry per person and node: `{node, held, did, name, slot}`.
var marks: Array[Dictionary] = []

var _balls: MultiMeshInstance3D = null
var _names: Array[Label3D] = []


## The marks for a list from `PresenceClientNode.participants_changed`. A node somebody both holds
## and has selected is marked once, as held.
static func marks_of(people: Array) -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	var used: Dictionary = {}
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
			out.append({"node": nodes[i], "held": i < held.size(), "did": str(p["did"]), "name": name_of(p), "slot": slot})
	return out


## What to call somebody: as their avatar is, and somebody at a desk who gave no name likewise.
static func name_of(person: Dictionary) -> String:
	var did: String = str(person.get("did", ""))
	var given: String = str(person.get("name", ""))
	if given.strip_edges() == "" and person.get("surface", "") == "desk":
		return "Desk user %s" % did.right(4)
	return AvatarScript.shown_name(given, did)


## The people at desks, for the Session page. Avatars show who is here in a headset.
static func desk_names(people: Array, own_did: String) -> PackedStringArray:
	var out := PackedStringArray()
	for p: Dictionary in people:
		if p.get("surface", "") == "desk":
			out.append("you" if own_did != "" and str(p["did"]) == own_did else name_of(p))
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
	_balls.multimesh.visible_instance_count = marks.size()
	for i: int in marks.size():
		_balls.multimesh.set_instance_color(i, Color(_colour(marks[i]), HELD_ALPHA if marks[i]["held"] else SELECTED_ALPHA))
		_hide_ball(i)


## Every frame: `locate.call(node)` gives `[position in the world, radius the node is drawn at]`, or an
## empty array for a node that is not drawn here.
func follow(locate: Callable) -> void:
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
	mesh.radial_segments = 20
	mesh.rings = 10
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	mat.no_depth_test = true
	mat.vertex_color_use_as_albedo = true
	mat.vertex_color_is_srgb = true
	mesh.material = mat
	var mm := MultiMesh.new()
	mm.transform_format = MultiMesh.TRANSFORM_3D
	mm.use_colors = true
	mm.mesh = mesh
	mm.instance_count = MAX_MARKS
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
	add_child(label)
	return label
