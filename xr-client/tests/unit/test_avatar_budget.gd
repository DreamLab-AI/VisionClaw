extends "res://addons/gut/test.gd"

# Remote avatars sit inside FrameBudget's other_tris. The head alone was once a default SphereMesh
# (4 224 triangles); a whole person now costs a quarter of that.

const PersonLook := preload("res://scripts/person_look.gd")



func test_a_person_is_budget_sized() -> void:
	var total: int = 0
	for mesh: ArrayMesh in [PersonLook.head_mesh(), PersonLook.body_mesh(), PersonLook.hand_mesh(), PersonLook.hand_mesh()]:
		total += mesh.get_faces().size() / 3
		assert_eq(mesh.get_surface_count(), 1, "one draw call each")
	gut.p("triangles of one person: %d" % total)
	assert_lte(total, 1100, "head, body and hands")


func test_somebody_far_off_costs_a_third_of_that() -> void:
	var hand: int = PersonLook.far_hand_mesh().get_faces().size() / 3
	assert_lte(PersonLook.far_mesh().get_faces().size() / 3 + 2 * hand, 350)
