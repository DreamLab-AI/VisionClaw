extends "res://addons/gut/test.gd"

# Role vocabulary + procedural frames (scripts/agent_role.gd). Six roles must be
# distinguishable by silhouette, colour AND badge letters; frames are built at
# runtime from struts and cached per role; inference reads names before tasks.

const Role := preload("res://scripts/agent_role.gd")


func test_six_roles_have_distinct_badges_and_colours() -> void:
	var badges: Dictionary = {}
	var colours: Dictionary = {}
	for k: String in Role.role_keys():
		assert_true(Role.is_role(k))
		badges[Role.badge_of(k)] = true
		colours[Role.color_of(k)] = true
		assert_eq(Role.badge_of(k).length(), 2, "two-letter badge for %s" % k)
	assert_eq(badges.size(), 6, "badges unique")
	assert_eq(colours.size(), 6, "accents unique")
	assert_eq(Role.badge_of("nonsense"), "AG", "unknown → generic badge")


func test_inference_prefers_name_then_task_then_generic() -> void:
	assert_eq(Role.infer("Architect", ""), "architect")
	assert_eq(Role.infer("Analyst", ""), "analyst")
	assert_eq(Role.infer("Coder", ""), "coder")
	assert_eq(Role.infer("Reviewer", ""), "reviewer")
	assert_eq(Role.infer("Tester", ""), "tester")
	assert_eq(Role.infer("Optimizer", ""), "optimizer")
	assert_eq(Role.infer("swarm-architect-2", ""), "architect", "real swarm naming")
	assert_eq(Role.infer("agent 42", "Reviewing: Access policy"), "reviewer", "task reveals the role")
	assert_eq(Role.infer("Optimizer-7", "Testing: X"), "optimizer", "name wins over task")
	assert_eq(Role.infer("agent 9", ""), "generic")
	assert_eq(Role.infer("", "Refactoring: parser"), "coder")


func test_every_role_has_a_frame_of_struts() -> void:
	for k: String in Role.role_keys() + ["generic"]:
		var struts: Array[Transform3D] = Role.struts(k)
		assert_between(struts.size(), 1, 2 * Role.RING_SEGMENTS, "%s stays cheap" % k)
		assert_same(struts, Role.struts(k), "worked out once")
		# Fits the ~0.42 m silhouette envelope and never collapses to a point.
		var box := AABB()
		for i: int in struts.size():
			assert_gt(struts[i].basis.determinant(), 0.0, "not turned inside out")
			var strut: AABB = struts[i] * AABB(Vector3.ONE * -0.5, Vector3.ONE)
			box = strut if i == 0 else box.merge(strut)
		assert_between(box.get_longest_axis_size(), 0.30, 0.48, "%s width %.2f m" % [k, box.get_longest_axis_size()])
	assert_same(Role.struts("unknown"), Role.struts("generic"), "unknown role uses the generic hoop")


func test_a_hoop_is_closed_and_round() -> void:
	var struts: Array[Transform3D] = Role.struts("generic")
	for i: int in struts.size():
		var end: Vector3 = struts[i] * Vector3(0, 0.5, 0)
		var next: Vector3 = struts[(i + 1) % struts.size()] * Vector3(0, -0.5, 0)
		assert_almost_eq(end, next, Vector3.ONE * 1.0e-5, "each strut ends where the next begins, and no further")
		assert_almost_eq(end.length(), Role.HOOP_RADIUS, 1.0e-5)
		var b: Basis = struts[i].basis
		assert_almost_eq(b.x.normalized(), struts[i].origin.normalized(), Vector3.ONE * 1.0e-5, "X points outwards")
		assert_almost_eq(b.z.normalized(), Vector3.DOWN, Vector3.ONE * 1.0e-5)
		# The shader turns both ends of a strut by half a piece, onto the direction of the hoop there.
		var half: float = PI / Role.RING_SEGMENTS
		var ahead: Vector3 = b.y.normalized() * cos(half) - b.x.normalized() * sin(half)
		var other: Basis = struts[(i + 1) % struts.size()].basis
		assert_almost_eq(ahead, other.y.normalized() * cos(half) + other.x.normalized() * sin(half), Vector3.ONE * 1.0e-5, "both cut alike")


func test_the_shader_cuts_a_hoop_where_its_pieces_meet() -> void:
	var code: String = FileAccess.get_file_as_string("res://materials/agent_frame_common.gdshaderinc")
	assert_string_contains(code, "HALF_PIECE = %.8f;" % (PI / Role.RING_SEGMENTS))
	for k: String in Role.role_keys() + ["generic", "unknown"]:
		assert_eq(Role.is_hooped(k), Role.struts(k).size() % Role.RING_SEGMENTS == 0, k)
