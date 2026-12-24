extends RefCounted

## Agent role vocabulary for embodiment (embodiment plan §2.2, revived from the
## 2025 desktop type→geometry vocabulary): six roles, each with a distinct
## silhouette ("frame" of struts around the core), an accent colour and a
## two-letter badge — colour alone is never the only cue. A frame is a list of box
## struts, worked out once a role; crowd_view.gd draws those of every agent, whatever
## its role, as one MultiMesh of boxes.
##
## Roles are inferred from an agent's display name and task text; anything
## unrecognised gets the neutral "generic" hoop.

const FRAME_HALF_WIDTH := 0.21      # overall width ≈ 0.42 m
const STRUT := 0.018                # strut thickness (m)
const RING_SEGMENTS := 28
const FAR_SIDES := 12
const HOOP_RADIUS := FRAME_HALF_WIDTH - 0.02

const ROLES: Dictionary = {
	"architect": {"badge": "AR", "label": "Architect", "color": Color("#56CFE1")},
	"analyst":   {"badge": "AN", "label": "Analyst",   "color": Color("#F6BD60")},
	"coder":     {"badge": "CO", "label": "Coder",     "color": Color("#7B9EFF")},
	"reviewer":  {"badge": "RE", "label": "Reviewer",  "color": Color("#D98ACD")},
	"tester":    {"badge": "TE", "label": "Tester",    "color": Color("#8FD175")},
	"optimizer": {"badge": "OP", "label": "Optimizer", "color": Color("#F08A62")},
	"generic":   {"badge": "AG", "label": "Agent",     "color": Color(0.78, 0.82, 0.9)},
}

# Keyword → role, checked in order (first hit wins). Lower-case substrings.
const KEYWORDS: Array = [
	["architect", "architect"], ["design", "architect"], ["mapping", "architect"],
	["analy", "analyst"], ["research", "analyst"],
	["coder", "coder"], ["coding", "coder"], ["refactor", "coder"], ["implement", "coder"], ["develop", "coder"],
	["review", "reviewer"], ["audit", "reviewer"], ["judge", "reviewer"],
	["tester", "tester"], ["testing", "tester"], ["test", "tester"], ["qa", "tester"], ["verif", "tester"],
	["optimi", "optimizer"], ["perf", "optimizer"], ["tuning", "optimizer"],
]

static var _struts: Dictionary = {}
static var _far_hoops: Dictionary = {}


static func role_keys() -> Array:
	return ["architect", "analyst", "coder", "reviewer", "tester", "optimizer"]


static func is_role(key: String) -> bool:
	return ROLES.has(key)


static func badge_of(key: String) -> String:
	return String((ROLES.get(key, ROLES["generic"]) as Dictionary)["badge"])


static func color_of(key: String) -> Color:
	return (ROLES.get(key, ROLES["generic"]) as Dictionary)["color"]


static func label_of(key: String) -> String:
	return String((ROLES.get(key, ROLES["generic"]) as Dictionary)["label"])


## Infer a role from free text (display name + task line). Name wins over task
## because the task verb of a generic agent can mention testing or review.
static func infer(display_name: String, task: String = "") -> String:
	var from_name: String = _match(display_name)
	if from_name != "generic":
		return from_name
	return _match(task)


static func _match(text: String) -> String:
	var t: String = text.to_lower()
	if t.is_empty():
		return "generic"
	for pair: Array in KEYWORDS:
		if t.contains(String(pair[0])):
			return String(pair[1])
	return "generic"


## The straight struts of a role's frame, each the transform of a unit box in the agent's own
## space. The roles with hoops have none.
static func struts(key: String) -> Array[Transform3D]:
	var k: String = key if ROLES.has(key) else "generic"
	if not _struts.has(k):
		_struts[k] = _build_frame(k)
	return _struts[k]


static func _build_frame(key: String) -> Array[Transform3D]:
	var out: Array[Transform3D] = []
	var w: float = FRAME_HALF_WIDTH
	match key:
		"architect":
			# Square bracket cage: "[ ]" in the XY plane and again in the ZY plane.
			for plane: int in range(2):
				for side: float in [-1.0, 1.0]:
					var x: float = side * w
					_strut(out, _p(plane, x, -0.17, 0.0), _p(plane, x, 0.17, 0.0))
					_strut(out, _p(plane, x, 0.17, 0.0), _p(plane, side * (w - 0.09), 0.17, 0.0))
					_strut(out, _p(plane, x, -0.17, 0.0), _p(plane, side * (w - 0.09), -0.17, 0.0))
		"coder":
			# Two opposing chevrons "< >" in XY, repeated in ZY.
			for plane: int in range(2):
				for side: float in [-1.0, 1.0]:
					var tip: float = side * w
					var base: float = side * (w - 0.10)
					_strut(out, _p(plane, base, 0.16, 0.0), _p(plane, tip, 0.0, 0.0))
					_strut(out, _p(plane, tip, 0.0, 0.0), _p(plane, base, -0.16, 0.0))
		"reviewer":
			# Diamond frame in XY, repeated in ZY.
			for plane: int in range(2):
				var pts: Array = [_p(plane, 0.0, w, 0.0), _p(plane, w, 0.0, 0.0), _p(plane, 0.0, -w, 0.0), _p(plane, -w, 0.0, 0.0)]
				for i: int in range(4):
					_strut(out, pts[i], pts[(i + 1) % 4])
		"tester":
			# Three radial fins at 120°, each a spoke plus a short cap, in XY.
			for i: int in range(3):
				var ang: float = deg_to_rad(90.0 + 120.0 * float(i))
				var dir := Vector3(cos(ang), sin(ang), 0.0)
				var tangent := Vector3(-sin(ang), cos(ang), 0.0)
				_strut(out, dir * 0.15, dir * w)
				_strut(out, dir * w - tangent * 0.05, dir * w + tangent * 0.05)
	return out


## The hoops of a role's frame as twelve straight struts each, for an agent that is far off.
static func far_hoops(key: String) -> Array[Transform3D]:
	if not _far_hoops.has(key):
		var out: Array[Transform3D] = []
		for hoop: Transform3D in hoops(key):
			for i: int in FAR_SIDES:
				var ends: Array = [i, i + 1].map(func(k: int) -> Vector3:
					return hoop * (Vector3(cos(TAU * k / FAR_SIDES), 0.0, sin(TAU * k / FAR_SIDES)) * HOOP_RADIUS * 1.02))
				_strut(out, ends[0], ends[1], STRUT * 0.8)
		_far_hoops[key] = out
	return _far_hoops[key]


## The hoops of a role's frame, each the transform of [method hoop_mesh] in the agent's own space.
static func hoops(key: String) -> Array[Transform3D]:
	match key:
		"architect", "coder", "reviewer", "tester":
			return []
		"analyst":
			# One, a little wider, tilted 30° about X so it reads as a ring from the front too.
			var wide: float = FRAME_HALF_WIDTH / HOOP_RADIUS
			return [Transform3D(Basis(Vector3.RIGHT, deg_to_rad(30.0)).scaled_local(Vector3(wide, 1.0, wide)), Vector3.ZERO)]
		"optimizer":
			# Two parallel ones above and below the equator.
			return [Transform3D(Basis.IDENTITY, Vector3(0.0, 0.09, 0.0)), Transform3D(Basis.IDENTITY, Vector3(0.0, -0.09, 0.0))]
	return [Transform3D.IDENTITY]


## A level hoop of [constant HOOP_RADIUS], square across, with mitred joints.
static func hoop_mesh() -> ArrayMesh:
	var half: float = STRUT * 0.4
	var out: float = half / cos(PI / RING_SEGMENTS)
	# Round the square, outwards and up; seen along the hoop the corners run the same way.
	var corners: Array[Vector2] = [Vector2(out, half), Vector2(-out, half), Vector2(-out, -half), Vector2(out, -half)]
	var at := func(joint: int, corner: int) -> Vector3:
		var a: float = TAU * joint / RING_SEGMENTS
		var c: Vector2 = corners[corner % 4]
		return Vector3(cos(a) * (HOOP_RADIUS + c.x), c.y, sin(a) * (HOOP_RADIUS + c.x))
	var st := SurfaceTool.new()
	st.begin(Mesh.PRIMITIVE_TRIANGLES)
	for i: int in RING_SEGMENTS:
		for k: int in 4:
			for p: Vector2i in [Vector2i(0, 0), Vector2i(1, 0), Vector2i(1, 1), Vector2i(0, 0), Vector2i(1, 1), Vector2i(0, 1)]:
				st.add_vertex(at.call(i + p.x, k + p.y))
	return st.commit()


# Point in the XY plane (plane 0) or the ZY plane (plane 1).
static func _p(plane: int, x: float, y: float, z: float) -> Vector3:
	return Vector3(x, y, z) if plane == 0 else Vector3(z, y, x)


# One box strut from a to b.
static func _strut(out: Array[Transform3D], a: Vector3, b: Vector3, thickness: float = STRUT) -> void:
	var axis: Vector3 = b - a
	var length: float = axis.length()
	if length < 0.0005:
		return
	var y: Vector3 = axis / length
	var up := Vector3.UP if absf(y.dot(Vector3.UP)) < 0.99 else Vector3.RIGHT
	var x: Vector3 = up.cross(y).normalized()
	var z: Vector3 = x.cross(y).normalized()
	out.append(Transform3D(Basis(x * thickness, y * length, z * thickness), (a + b) * 0.5))
