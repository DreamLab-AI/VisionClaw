extends "res://addons/gut/test.gd"

# How another person is drawn: a colour and mark from their key, and which way they face.

const PersonLook := preload("res://scripts/person_look.gd")
const AgentAvatar := preload("res://scripts/agent_avatar.gd")
const AgentRole := preload("res://scripts/agent_role.gd")
const SpatialEnvironment := preload("res://scripts/spatial_environment.gd")
const AvatarScene := preload("res://scenes/Avatar.tscn")

# Full dichromacy, on linear RGB (Machado, Oliveira and Fernandes 2009, severity 1).
const SIGHT := {
	"ordinary": [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
	"protan": [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
	"deutan": [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]],
	"tritan": [[1.255528, -0.076749, -0.178779], [-0.078411, 0.930809, 0.147602], [0.004733, 0.691367, 0.303900]],
}
# The corpus-domain swatches (rust/src/domain_palette.rs).
const DOMAINS := ["4FC3F7", "81C784", "FFB74D", "CE93D8", "4DB6AC", "FFD54F", "646b9f", "438273",
	"C0793A", "EF5350", "FF7043", "78909C", "90A4AE"]


func _seen(c: Color, sight: Array) -> Vector3:
	var l: Color = c.srgb_to_linear()
	var out := Vector3.ZERO
	for i: int in 3:
		out[i] = clampf(sight[i][0] * l.r + sight[i][1] * l.g + sight[i][2] * l.b, 0.0, 1.0)
	return _oklab(out)


# OKLab, in hundredths.
func _oklab(l: Vector3) -> Vector3:
	var a: float = pow(0.4122214708 * l.x + 0.5363325363 * l.y + 0.0514459929 * l.z, 1.0 / 3.0)
	var b: float = pow(0.2119034982 * l.x + 0.6806995451 * l.y + 0.1073969566 * l.z, 1.0 / 3.0)
	var c: float = pow(0.0883024619 * l.x + 0.2817188376 * l.y + 0.6299787005 * l.z, 1.0 / 3.0)
	return 100.0 * Vector3(0.2104542553 * a + 0.793617785 * b - 0.0040720468 * c,
			1.9779984951 * a - 2.428592205 * b + 0.4505937099 * c,
			0.0259040371 * a + 0.7827717662 * b - 0.808675766 * c)


# Fixed answers: if they change, two headsets on different builds disagree about who is what colour.
func test_a_key_gives_the_same_look_everywhere() -> void:
	assert_eq(PersonLook.of_key("did:nostr:" + "a".repeat(64)), Vector2i(7, 0))
	assert_eq(PersonLook.of_key("did:nostr:" + "b".repeat(64)), Vector2i(0, 2))
	assert_eq(PersonLook.of_key("did:nostr:" + "A".repeat(64)), PersonLook.of_key("a".repeat(64)),
			"however the key is written")


func test_every_look_is_given_out() -> void:
	var seen: Dictionary = {}
	for i: int in 2000:
		seen[PersonLook.of_key("did:nostr:" + str(i).sha256_text())] = true
	assert_eq(seen.size(), PersonLook.COLOURS.size() * PersonLook.MARKS)


func test_colours_stay_apart_in_colour_blind_sight() -> void:
	for sight: String in SIGHT:
		var least: float = INF
		for i: int in PersonLook.COLOURS.size():
			for j: int in i:
				least = minf(least, _seen(PersonLook.COLOURS[i], SIGHT[sight]).distance_to(
						_seen(PersonLook.COLOURS[j], SIGHT[sight])))
		assert_gt(least, 16.0, "%s sight" % sight)


func test_colours_are_nobody_elses() -> void:
	var taken: Array[Color] = [AgentAvatar.COLOR_IDLE, AgentAvatar.COLOR_WORKING, AgentAvatar.COLOR_AWAITING,
		AgentAvatar.COLOR_SPEAKING, AgentAvatar.COLOR_DONE, SpatialEnvironment.HOVER_COLOR,
		SpatialEnvironment.GRAB_COLOR]
	for hex: String in DOMAINS:
		taken.append(Color(hex))
	for role: String in AgentRole.ROLES:
		taken.append(AgentRole.ROLES[role]["color"])
	for mine: Color in PersonLook.COLOURS:
		assert_gt(_seen(mine, SIGHT["ordinary"]).distance_to(_seen(AgentAvatar.COLOR_IDLE, SIGHT["ordinary"])), 10.0,
				"%s and the idle agents' slate" % mine.to_html(false))
		for other: Color in taken:
			assert_gt(_seen(mine, SIGHT["ordinary"]).distance_to(_seen(other, SIGHT["ordinary"])), 9.9,
					"%s and %s" % [mine.to_html(false), other.to_html(false)])


# The dark glass is the farthest forward thing on the head, and nothing dark is on the back.
func test_the_visor_is_in_front() -> void:
	var arrays: Array = PersonLook.near_mesh().surface_get_arrays(0)
	var points: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var paints: PackedVector2Array = arrays[Mesh.ARRAY_TEX_UV]
	var front: int = 0
	for i: int in points.size():
		if paints[i].y > 0.5:
			continue                     # the body
		if points[i].z < points[front].z:
			front = i
		if points[i].z > 0.06:
			assert_ne(int(paints[i].x), PersonLook.Paint.BLACK, "the back of the head is plain")
	assert_eq(int(paints[front].x), PersonLook.Paint.BLACK)


func test_faces_point_outwards() -> void:
	for mesh: ArrayMesh in [PersonLook.near_mesh(),
			PersonLook.hand_mesh(), PersonLook.far_mesh(), PersonLook.far_hand_mesh()]:
		# The signed volume of a closed skin; Godot's front faces run clockwise.
		var f: PackedVector3Array = mesh.get_faces()
		var volume: float = 0.0
		for i: int in range(0, f.size(), 3):
			volume -= f[i].dot(f[i + 1].cross(f[i + 2])) / 6.0
		assert_gt(volume, 0.0)


# What the shader makes of a hand: UV.y takes each vertex of a left one to the other side.
func test_left_and_right_hands_differ() -> void:
	var arrays: Array = PersonLook.hand_mesh().surface_get_arrays(0)
	var points: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
	var uv: PackedVector2Array = arrays[Mesh.ARRAY_TEX_UV]
	var right := AABB(points[0], Vector3.ZERO)
	var left := AABB(points[0] + Vector3(uv[0].y, 0, 0), Vector3.ZERO)
	for i: int in points.size():
		right = right.expand(points[i])
		left = left.expand(points[i] + Vector3(uv[i].y, 0, 0))
	assert_gt(left.get_center().x, 0.01, "the left thumb is on its right")
	assert_almost_eq(right.get_center().x, -left.get_center().x, 0.001, "and the right one's on its left")
	assert_almost_eq(right.size, left.size, Vector3.ONE * 0.001)
	assert_lt(left.position.z, -0.1, "fingers forward")
	assert_true(PersonLook.hand_mesh().custom_aabb.encloses(left.merge(right)), "neither is cut off at the edge of the view")
	for mesh: ArrayMesh in [PersonLook.hand_mesh(), PersonLook.far_hand_mesh()]:
		var a: Array = mesh.surface_get_arrays(0)
		for i: int in a[Mesh.ARRAY_VERTEX].size():
			if a[Mesh.ARRAY_VERTEX][i].z > 0.07:
				assert_eq(int(a[Mesh.ARRAY_TEX_UV][i].x), PersonLook.Paint.CUFF)


# Far off somebody is as large as near by, and has the same mark in the same places.
func test_somebody_far_off_has_the_outline_and_the_paints_of_somebody_near() -> void:
	var near: Dictionary = _boxes(PersonLook.near_mesh())
	var far: Dictionary = _boxes(PersonLook.far_mesh())
	assert_eq(far.size(), near.size(), "the same paints")
	for paint: int in near:
		assert_true(far.has(paint), "paint %d" % paint)
		assert_almost_eq(far[paint].get_center(), near[paint].get_center(), Vector3.ONE * 0.02, "paint %d" % paint)
		assert_almost_eq(far[paint].size, near[paint].size, Vector3.ONE * 0.04, "paint %d" % paint)
	var code: String = FileAccess.get_file_as_string("res://materials/person_common.gdshaderinc")
	assert_string_contains(code, "NECK = vec3(%.1f, %.2f, %.3f)" % [PersonLook.NECK.x, PersonLook.NECK.y, PersonLook.NECK.z])


# The box round each paint of `mesh`, with the body hung under a head that looks straight ahead.
func _boxes(mesh: ArrayMesh) -> Dictionary:
	var into := {}
	var a: Array = mesh.surface_get_arrays(0)
	for i: int in a[Mesh.ARRAY_VERTEX].size():
		var uv: Vector2 = a[Mesh.ARRAY_TEX_UV][i]
		var at: Vector3 = a[Mesh.ARRAY_VERTEX][i] + (PersonLook.NECK if uv.y > 0.5 else Vector3.ZERO)
		into[int(uv.x)] = into[int(uv.x)].expand(at) if into.has(int(uv.x)) else AABB(at, Vector3.ZERO)
	return into


# The numbers are written out in the shader.
func test_the_shader_knows_the_paints() -> void:
	assert_eq([PersonLook.Paint.LIGHT, PersonLook.Paint.BLACK, PersonLook.Paint.CROWN, PersonLook.Paint.BAND_1,
			PersonLook.Paint.BAND_3, PersonLook.Paint.CUFF], [1, 2, 3, 4, 6, 7])
	var code: String = FileAccess.get_file_as_string("res://materials/person_common.gdshaderinc")
	for pair: Array in [["PALE", PersonLook.PALE], ["DARK", PersonLook.DARK]]:
		var c: Color = pair[1]
		assert_string_contains(code, "%s = vec3(%.3f, %.3f, %.3f)" % [pair[0], c.r, c.g, c.b])


func _place(av: Node3D, turn: Quaternion) -> void:
	av.apply_pose(Vector3(1, 1.6, 2), turn, false, false)
	av._ease(1.0)


# The body is told only by the head: under it, upright, and turned the way it faces.
func test_the_body_hangs_from_the_head() -> void:
	var av: Node3D = AvatarScene.instantiate()
	add_child_autofree(av)
	for yaw: float in [0.0, 1.0, PI, -2.0]:
		var ahead: Vector3 = Basis(Vector3.UP, yaw) * Vector3.FORWARD
		# Level, straight down, straight up, and tipped on one side.
		for tilt: Quaternion in [Quaternion.IDENTITY, Quaternion(Vector3.RIGHT, -PI / 2.0),
				Quaternion(Vector3.RIGHT, PI / 2.0), Quaternion(Vector3.FORWARD, 0.6)]:
			_place(av, Quaternion(Vector3.UP, yaw) * tilt)
			var body: Node3D = av.get_node("Body")
			assert_almost_eq(-body.global_basis.z, ahead, Vector3.ONE * 0.001, "faces with the head")
			assert_almost_eq(body.global_basis.y, Vector3.UP, Vector3.ONE * 0.001, "upright")
			assert_lt(body.global_position.distance_to(av.head_position()), 0.15, "at the neck")
			var name_at: Vector3 = av.get_node("Head/Nameplate").global_position
			assert_almost_eq(name_at.y, 1.6 + 0.25, 0.001, "the name stays overhead")
	av.apply_pose(Vector3(1, 1.6, 2), Quaternion.IDENTITY, false, false)
	assert_false(av.get_node("LeftHand").visible, "no hand that is not tracked")


func test_a_person_is_not_shaped_like_an_agent_or_a_node() -> void:
	var boxes: Array = _boxes(PersonLook.near_mesh()).values()
	var shape: AABB = boxes.reduce(func(a: AABB, b: AABB) -> AABB: return a.merge(b))
	assert_true(PersonLook.REACH.encloses(shape), "and is not cut off at the edge of the view")
	assert_gt(shape.size.y, 2.0 * shape.size.x, "tall, where they are round")


func test_the_badge_is_small_print() -> void:
	var av: Node3D = AvatarScene.instantiate()
	add_child_autofree(av)
	var badge: Label3D = av.get_node("Head/DidBadge")
	var plate: Label3D = av.get_node("Head/Nameplate")
	av.set_avatar_identity("Alice", "did:nostr:" + "a".repeat(64), av.Proof.SERVER)
	assert_lt(badge.font_size * badge.pixel_size, 0.5 * plate.font_size * plate.pixel_size)
	av.set_lod_level(0)
	av.set_viewer_distance(1.5)
	assert_true(badge.visible)
	av.set_viewer_distance(2.5)
	assert_true(badge.visible, "not until it is out of reach")
	av.set_viewer_distance(3.0)
	assert_false(badge.visible)
	assert_true(plate.visible, "the name stays")
	av.set_viewer_distance(2.5)
	assert_false(badge.visible, "and no flicker on the way back")
	av.set_proof(av.Proof.NOBODY)
	av.set_viewer_distance(4.0)
	assert_true(badge.visible, "a warning is always shown")
	assert_eq(av.shown_name("x".repeat(40), "").length(), 24)


# The name is the other person's text. A line break in it would grow the plate over the badge, where
# it could hide a warning or write its own.
func test_a_name_is_one_line() -> void:
	var av: Node3D = AvatarScene.instantiate()
	add_child_autofree(av)
	var forged: String = "Bob\n\nkey checked\r\tby%sserver%s" % [char(0x2028), char(0x85)]
	av.set_avatar_identity(forged, "did:nostr:" + "a".repeat(64), av.Proof.NOBODY)
	var shown: String = (av.get_node("Head/Nameplate") as Label3D).text
	for code: int in [0x09, 0x0a, 0x0d, 0x85, 0x2028, 0x2029]:
		assert_false(shown.contains(char(code)), "U+%04X" % code)
	assert_string_starts_with(shown, "Bob")
	assert_string_starts_with(av.shown_name("\n%s\n" % char(0x2029), "did:nostr:abcd1234"), "XR User 1234")


func test_a_suit_has_shoulders_and_a_flat_waist_at_both_distances() -> void:
	for mesh: ArrayMesh in [PersonLook.near_mesh(), PersonLook.far_mesh()]:
		var a := mesh.surface_get_arrays(0)
		var waist := 0.0
		var shoulder := 0.0
		for i in a[Mesh.ARRAY_VERTEX].size():
			var point: Vector3 = a[Mesh.ARRAY_VERTEX][i]
			if a[Mesh.ARRAY_TEX_UV][i].y < 0.5:
				continue
			if point.y < -0.53:
				waist = maxf(waist, absf(point.x))
			if point.y > -0.20:
				shoulder = maxf(shoulder, absf(point.x))
		assert_gt(waist, shoulder * 0.5, "a broad hem instead of a spike")
		assert_gt(shoulder, waist, "the jacket narrows toward the waist")


func test_neck_reaches_the_helmet_in_both_meshes() -> void:
	for mesh: ArrayMesh in [PersonLook.near_mesh(), PersonLook.far_mesh()]:
		var a := mesh.surface_get_arrays(0)
		var top := -INF
		for i in a[Mesh.ARRAY_VERTEX].size():
			if a[Mesh.ARRAY_TEX_UV][i].y > 0.5:
				top = maxf(top, a[Mesh.ARRAY_VERTEX][i].y)
		assert_gte(top, 0.0, "the jacket reaches the neck pivot")
