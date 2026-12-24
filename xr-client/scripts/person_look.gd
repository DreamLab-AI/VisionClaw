extends RefCounted
## How another person is drawn: the colour and the mark their key gives them, and the meshes of the
## head, body and hands. Used via `preload`, like the other helpers here.
##
## Everything is made in code, once: everybody has the same head, body and hands, and crowd_view.gd
## draws all of each kind in one call. A vertex says which of a person's colours it takes (Paint)
## and the shader (person_common.gdshaderinc) mixes that with the person's look.

## Eight colours, chosen by search (OKLab, distances in hundredths): 16 apart from each other in
## ordinary sight and in full protan, deutan and tritan simulation, and 10 from the domain, agent
## role, agent state and highlight colours. test_person_look.gd holds them to that. The order is
## part of the look: changing it changes everybody's colour.
const COLOURS: Array[Color] = [
	Color("c7feab"), Color("2cd308"), Color("f5b0f0"), Color("890659"),
	Color("b47a99"), Color("5223b8"), Color("5d6ffb"), Color("c9130a"),
]
## A second cue, for people whose colours are the same or hard to tell apart: none to three pale
## bands round the body, and from 4 on the same again with a pale crown to the head.
const MARKS: int = 8

const PALE := Color("f2f5fa")
const DARK := Color("10141c")

## What a vertex is painted with, in UV.x. The numbers are in person_common.gdshaderinc too.
enum Paint {
	OWN, LIGHT, BLACK,
	## Pale for marks from 4 on.
	CROWN,
	## Pale when the mark has one, two or three bands.
	BAND_1, BAND_2, BAND_3,
}

## Where the head turns, seen from the eyes, and so where the body hangs from.
const NECK := Vector3(0.0, -0.11, 0.085)

static var _head: ArrayMesh = null
static var _body: ArrayMesh = null
static var _hands: Array[ArrayMesh] = [null, null]


## `{colour, mark}`, indexes that every headset works out alike from the key alone. SHA-256 rather
## than String.hash(), whose result the engine does not promise to keep.
static func of_key(did: String) -> Vector2i:
	var key: String = did.substr(did.rfind(":") + 1).strip_edges().to_lower()
	var digest: PackedByteArray = key.sha256_buffer()
	return Vector2i(digest[0] % COLOURS.size(), digest[1] % MARKS)


## The head, seen from the eyes: the pose sent is the headset's, so the visor is at the origin and
## the skull behind it. It looks along -Z.
static func head_mesh() -> ArrayMesh:
	if _head == null:
		var st := _begin()
		_loft(st, Vector3.AXIS_Y, 14, 2.4, [
			[-0.135, 0.0, 0.060, 0.040, 0.050], [-0.105, 0.0, 0.070, 0.066, 0.082],
			[-0.030, 0.0, 0.085, 0.080, 0.100], [0.050, 0.0, 0.088, 0.084, 0.104],
			[0.078, 0.0, 0.089, 0.078, 0.097], [0.108, 0.0, 0.090, 0.060, 0.076],
			[0.124, 0.0, 0.092, 0.032, 0.042],
		], [Paint.OWN, Paint.OWN, Paint.OWN, Paint.OWN, Paint.CROWN, Paint.CROWN])
		# The visor is what shows the front: a pale rim, seen from the side too, and dark glass.
		_loft(st, Vector3.AXIS_Z, 12, 4.0, [
			[-0.038, 0.0, 0.005, 0.084, 0.040], [-0.028, 0.0, 0.005, 0.092, 0.048],
			[0.050, 0.0, 0.005, 0.092, 0.048],
		], [Paint.LIGHT, Paint.LIGHT])
		_loft(st, Vector3.AXIS_Z, 12, 4.0, [
			[-0.058, 0.0, 0.005, 0.066, 0.024], [-0.046, 0.0, 0.005, 0.078, 0.034],
			[-0.030, 0.0, 0.005, 0.078, 0.034],
		], [Paint.BLACK, Paint.BLACK])
		_head = _end(st)
	return _head


## Neck, shoulders and chest down from [constant NECK], ending in a point: a suggestion of somebody
## standing there, with nothing that could be taken for tracked arms or legs.
static func body_mesh() -> ArrayMesh:
	if _body == null:
		var st := _begin()
		_loft(st, Vector3.AXIS_Y, 14, 2.3, [
			[-0.620, 0.0, 0.0, 0.030, 0.024], [-0.540, 0.0, 0.0, 0.092, 0.066],
			[-0.405, 0.0, 0.0, 0.146, 0.092], [-0.375, 0.0, 0.0, 0.155, 0.096],
			[-0.340, 0.0, 0.0, 0.165, 0.099], [-0.310, 0.0, 0.0, 0.172, 0.101],
			[-0.275, 0.0, 0.0, 0.180, 0.103], [-0.245, 0.0, 0.0, 0.186, 0.103],
			[-0.150, 0.0, 0.0, 0.186, 0.092], [-0.105, 0.0, 0.0, 0.130, 0.072],
			[-0.075, 0.0, 0.0, 0.056, 0.052], [0.020, 0.0, 0.0, 0.044, 0.046],
		], [Paint.OWN, Paint.OWN, Paint.BAND_3, Paint.OWN, Paint.BAND_2, Paint.OWN, Paint.BAND_1,
			Paint.OWN, Paint.OWN, Paint.OWN, Paint.OWN])
		_body = _end(st)
	return _body


## A mitten that points along -Z, as the controller's aim does. The thumb is on the inner side, and
## the left cuff is pale and the right one dark.
static func hand_mesh(left: bool) -> ArrayMesh:
	var side: int = 0 if left else 1
	if _hands[side] == null:
		var st := _begin()
		var cuff: int = Paint.LIGHT if left else Paint.BLACK
		var inner: float = 1.0 if left else -1.0
		_loft(st, Vector3.AXIS_Z, 10, 2.6, [
			[-0.115, 0.0, 0.0, 0.010, 0.006], [-0.080, 0.0, 0.0, 0.032, 0.013],
			[-0.025, 0.0, 0.0, 0.043, 0.018], [0.030, 0.0, 0.0, 0.036, 0.020],
			[0.034, 0.0, 0.0, 0.040, 0.029], [0.075, 0.0, 0.0, 0.040, 0.029],
		], [Paint.OWN, Paint.OWN, Paint.OWN, cuff, cuff])
		_loft(st, Vector3.AXIS_Z, 6, 2.0, [
			[-0.058, inner * 0.076, 0.004, 0.006, 0.006], [-0.036, inner * 0.068, 0.003, 0.013, 0.012],
			[0.020, inner * 0.030, 0.0, 0.015, 0.013],
		], [Paint.OWN, Paint.OWN])
		_hands[side] = _end(st)
	return _hands[side]


static func _begin() -> SurfaceTool:
	var st := SurfaceTool.new()
	st.begin(Mesh.PRIMITIVE_TRIANGLES)
	return st


static func _end(st: SurfaceTool) -> ArrayMesh:
	st.generate_normals()
	st.index()
	return st.commit()


# A closed skin over rings laid along `axis` (Y or Z), in ascending order. A ring is
# [place on the axis, centre x, centre of the other axis, half width, half depth]; `power` 2 makes it
# an ellipse and more makes it squarer. `paints` has one Paint for each band between two rings.
static func _loft(st: SurfaceTool, axis: int, sides: int, power: float, rings: Array, paints: Array) -> void:
	var points: Array[PackedVector3Array] = []
	for ring: Array in rings:
		var line := PackedVector3Array()
		for i: int in sides:
			var a: float = TAU * (float(i) + 0.5) / float(sides)
			var u: float = ring[1] + ring[3] * signf(cos(a)) * pow(absf(cos(a)), 2.0 / power)
			var v: float = ring[2] + ring[4] * signf(sin(a)) * pow(absf(sin(a)), 2.0 / power)
			line.append(Vector3(u, ring[0], v) if axis == Vector3.AXIS_Y else Vector3(u, v, ring[0]))
		points.append(line)
	var inks: Array = paints.map(func(paint: int) -> Vector2: return Vector2(paint, 0.0))
	# Seen along +Y the (x, z) circle runs the other way round from the (x, y) one along +Z.
	var flip: bool = axis == Vector3.AXIS_Z
	for b: int in rings.size() - 1:
		for i: int in sides:
			var j: int = (i + 1) % sides
			var low: PackedVector3Array = points[b]
			var high: PackedVector3Array = points[b + 1]
			_triangle(st, inks[b], low[i], low[j], high[j], flip)
			_triangle(st, inks[b], low[i], high[j], high[i], flip)
	var first: PackedVector3Array = points[0]
	var last: PackedVector3Array = points[-1]
	for i: int in range(1, sides - 1):
		_triangle(st, inks[0], first[0], first[i + 1], first[i], flip)
		_triangle(st, inks[-1], last[0], last[i], last[i + 1], flip)


static func _triangle(st: SurfaceTool, ink: Vector2, a: Vector3, b: Vector3, c: Vector3, flip: bool) -> void:
	st.set_uv(ink)
	st.add_vertex(a)
	st.add_vertex(c if flip else b)
	st.add_vertex(b if flip else c)
