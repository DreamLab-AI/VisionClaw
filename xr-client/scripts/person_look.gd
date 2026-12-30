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
	Color("b4759c"), Color("5223b8"), Color("5d6ffb"), Color("c9130a"),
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
	## Pale on a left hand and dark on a right one.
	CUFF,
}

## Where the head turns, seen from the eyes, and so where the body hangs from.
const NECK := Vector3(0.0, -0.11, 0.085)
## Room for the body whichever way it hangs from the head, which the meshes know nothing of.
const REACH := AABB(Vector3(-0.8, -0.8, -0.8), Vector3(1.6, 1.6, 1.6))

static var _near: ArrayMesh = null
static var _hand: ArrayMesh = null
static var _far: ArrayMesh = null
static var _far_hand: ArrayMesh = null


## `{colour, mark}`, indexes that every headset works out alike from the key alone. SHA-256 rather
## than String.hash(), whose result the engine does not promise to keep.
static func of_key(did: String) -> Vector2i:
	var key: String = did.substr(did.rfind(":") + 1).strip_edges().to_lower()
	var digest: PackedByteArray = key.sha256_buffer()
	return Vector2i(digest[0] % COLOURS.size(), digest[1] % MARKS)


## Somebody near by, in the place of the head: seen from the eyes, as the pose sent is the headset's,
## so the visor is at the origin and the skull behind it. It looks along -Z. The body is neck,
## shoulders and chest down from [constant NECK], ending at the waist: a suggestion of somebody standing
## there, with nothing that could be taken for tracked arms or legs. It turns under the head, so its
## vertices have UV.y 1 and the shader hangs them there (person_common.gdshaderinc).
static func near_mesh() -> ArrayMesh:
	if _near == null:
		var st := _begin()
		_loft(st, Vector3.AXIS_Y, 14, 2.3, [
			[-0.555, 0.0, 0.0, 0.113, 0.070], [-0.525, 0.0, 0.0, 0.136, 0.085],
			[-0.405, 0.0, 0.0, 0.146, 0.092], [-0.375, 0.0, 0.0, 0.155, 0.096],
			[-0.340, 0.0, 0.0, 0.165, 0.099], [-0.310, 0.0, 0.0, 0.172, 0.101],
			[-0.275, 0.0, 0.0, 0.180, 0.103], [-0.245, 0.0, 0.0, 0.186, 0.103],
			[-0.150, 0.0, 0.0, 0.201, 0.094], [-0.109, 0.0, 0.0, 0.166, 0.079],
			[-0.076, 0.0, 0.0, 0.085, 0.070], [0.020, 0.0, 0.0, 0.044, 0.046],
		], [Paint.OWN, Paint.OWN, Paint.BAND_3, Paint.OWN, Paint.BAND_2, Paint.OWN, Paint.BAND_1,
			Paint.OWN, Paint.OWN, Paint.OWN, Paint.OWN], 1.0)
		_loft(st, Vector3.AXIS_Y, 14, 2.4, [
			[-0.135, 0.0, 0.060, 0.054, 0.065], [-0.105, 0.0, 0.070, 0.066, 0.082],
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
		_near = _end(st)
		_near.custom_aabb = REACH
	return _near


## A mitten that points along -Z, as the controller's aim does, with the thumb on the inner side.
## This is the right one; the shader puts the thumb on the other side for a left one, by UV.y, so
## that one call draws both. The left cuff is pale and the right one dark.
static func hand_mesh() -> ArrayMesh:
	if _hand == null:
		var st := _begin()
		_loft(st, Vector3.AXIS_Z, 10, 2.6, [
			[-0.110, 0.0, 0.0, 0.026, 0.011], [-0.087, 0.0, 0.0, 0.037, 0.016],
			[-0.025, 0.0, 0.0, 0.043, 0.018], [0.030, 0.0, 0.0, 0.036, 0.020],
			[0.034, 0.0, 0.0, 0.040, 0.029], [0.075, 0.0, 0.0, 0.040, 0.029],
		], [Paint.OWN, Paint.OWN, Paint.OWN, Paint.CUFF, Paint.CUFF])
		_loft(st, Vector3.AXIS_Z, 6, 2.0, [
			[-0.058, -0.076, 0.004, 0.006, 0.006], [-0.036, -0.068, 0.003, 0.013, 0.012],
			[0.020, -0.030, 0.0, 0.015, 0.013],
		], [Paint.OWN, Paint.OWN])
		_hand = _end(st)
		# With room for a left thumb.
		_hand.custom_aabb = AABB(Vector3(-0.09, -0.035, -0.12), Vector3(0.18, 0.07, 0.2))
	return _hand


## Somebody farther off, made as [method near_mesh] is: its outline, visor, bands and crown, with
## fewer corners.
static func far_mesh() -> ArrayMesh:
	if _far == null:
		var st := _begin()
		_loft(st, Vector3.AXIS_Y, 8, 2.4, [
			[-0.135, 0.0, 0.060, 0.054, 0.066], [-0.030, 0.0, 0.085, 0.084, 0.104],
			[0.078, 0.0, 0.089, 0.081, 0.100], [0.124, 0.0, 0.092, 0.034, 0.044],
		], [Paint.OWN, Paint.OWN, Paint.CROWN])
		for visor: Array in [
				[Paint.LIGHT, [-0.038, 0.0, 0.005, 0.090, 0.046], [0.050, 0.0, 0.005, 0.092, 0.048]],
				[Paint.BLACK, [-0.058, 0.0, 0.005, 0.066, 0.026], [-0.030, 0.0, 0.005, 0.078, 0.034]]]:
			_loft(st, Vector3.AXIS_Z, 8, 4.0, [visor[1], visor[2]], [visor[0]])
		_loft(st, Vector3.AXIS_Y, 8, 2.3, [
			[-0.555, 0.0, 0.0, 0.122, 0.075], [-0.405, 0.0, 0.0, 0.150, 0.095],
			[-0.375, 0.0, 0.0, 0.159, 0.099], [-0.340, 0.0, 0.0, 0.169, 0.102],
			[-0.310, 0.0, 0.0, 0.176, 0.104], [-0.275, 0.0, 0.0, 0.184, 0.106],
			[-0.245, 0.0, 0.0, 0.190, 0.106], [-0.150, 0.0, 0.0, 0.207, 0.097],
			[-0.076, 0.0, 0.0, 0.087, 0.072], [0.020, 0.0, 0.0, 0.046, 0.048],
		], [Paint.OWN, Paint.BAND_3, Paint.OWN, Paint.BAND_2, Paint.OWN, Paint.BAND_1, Paint.OWN, Paint.OWN, Paint.OWN], 1.0)
		_far = _end(st)
		_far.custom_aabb = REACH
	return _far


## A hand of somebody far off: a palm and a cuff.
static func far_hand_mesh() -> ArrayMesh:
	if _far_hand == null:
		var st := _begin()
		_loft(st, Vector3.AXIS_Z, 6, 2.6, [
			[-0.110, 0.0, 0.0, 0.027, 0.012], [-0.025, 0.0, 0.0, 0.045, 0.019],
			[0.032, 0.0, 0.0, 0.040, 0.027], [0.075, 0.0, 0.0, 0.040, 0.029],
		], [Paint.OWN, Paint.OWN, Paint.CUFF])
		_far_hand = _end(st)
	return _far_hand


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
# UV.y is `mark`, or twice how far a ring's centre is off X: what brings it to the other side.
static func _loft(st: SurfaceTool, axis: int, sides: int, power: float, rings: Array, paints: Array, mark: float = 0.0) -> void:
	var points: Array[PackedVector3Array] = []
	for ring: Array in rings:
		var line := PackedVector3Array()
		for i: int in sides:
			var a: float = TAU * (float(i) + 0.5) / float(sides)
			var u: float = ring[1] + ring[3] * signf(cos(a)) * pow(absf(cos(a)), 2.0 / power)
			var v: float = ring[2] + ring[4] * signf(sin(a)) * pow(absf(sin(a)), 2.0 / power)
			line.append(Vector3(u, ring[0], v) if axis == Vector3.AXIS_Y else Vector3(u, v, ring[0]))
		points.append(line)
	# Seen along +Y the (x, z) circle runs the other way round from the (x, y) one along +Z.
	var flip: bool = axis == Vector3.AXIS_Z
	var ink := func(band: int, ring: int) -> Vector2: return Vector2(paints[band], mark - 2.0 * rings[ring][1])
	for b: int in rings.size() - 1:
		var below: Vector2 = ink.call(b, b)
		var above: Vector2 = ink.call(b, b + 1)
		for i: int in sides:
			var j: int = (i + 1) % sides
			var low: PackedVector3Array = points[b]
			var high: PackedVector3Array = points[b + 1]
			_triangle(st, [below, below, above], low[i], low[j], high[j], flip)
			_triangle(st, [below, above, above], low[i], high[j], high[i], flip)
	var first: PackedVector3Array = points[0]
	var last: PackedVector3Array = points[-1]
	var bottom: Vector2 = ink.call(0, 0)
	var top: Vector2 = ink.call(-1, -1)
	for i: int in range(1, sides - 1):
		_triangle(st, [bottom, bottom, bottom], first[0], first[i + 1], first[i], flip)
		_triangle(st, [top, top, top], last[0], last[i], last[i + 1], flip)


static func _triangle(st: SurfaceTool, inks: Array[Vector2], a: Vector3, b: Vector3, c: Vector3, flip: bool) -> void:
	st.set_uv(inks[0])
	st.add_vertex(a)
	st.set_uv(inks[2] if flip else inks[1])
	st.add_vertex(c if flip else b)
	st.set_uv(inks[1] if flip else inks[2])
	st.add_vertex(b if flip else c)
