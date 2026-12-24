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


func test_every_role_has_a_frame_of_struts_or_hoops() -> void:
	for k: String in Role.role_keys() + ["generic"]:
		var struts: Array[Transform3D] = Role.struts(k)
		assert_ne(struts.is_empty(), Role.hoops(k).is_empty(), "%s: one or the other" % k)
		assert_lte(struts.size(), 16, "%s stays cheap" % k)
		assert_same(struts, Role.struts(k), "worked out once")
		# Fits the ~0.42 m silhouette envelope and never collapses to a point.
		var box := AABB()
		var parts: Array[AABB] = []
		for strut: Transform3D in struts:
			assert_gt(strut.basis.determinant(), 0.0, "not turned inside out")
			parts.append(strut * AABB(Vector3.ONE * -0.5, Vector3.ONE))
		for hoop: Transform3D in Role.hoops(k):
			parts.append(hoop * Role.hoop_mesh().get_aabb())
		for i: int in parts.size():
			box = parts[i] if i == 0 else box.merge(parts[i])
		assert_between(box.get_longest_axis_size(), 0.30, 0.48, "%s width %.2f m" % [k, box.get_longest_axis_size()])
	assert_eq(Role.hoops("unknown"), Role.hoops("generic"), "unknown role uses the generic hoop")


func test_a_hoop_faces_outwards() -> void:
	# The signed volume of the skin; Godot's front faces run clockwise.
	var f: PackedVector3Array = Role.hoop_mesh().get_faces()
	assert_eq(f.size() / 3, Role.RING_SEGMENTS * 8, "no ends")
	var volume: float = 0.0
	for i: int in range(0, f.size(), 3):
		volume -= f[i].dot(f[i + 1].cross(f[i + 2])) / 6.0
	assert_gt(volume, 0.0)
