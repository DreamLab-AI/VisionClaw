extends "res://addons/gut/test.gd"

# Remote avatars sit inside FrameBudget's other_tris. The head alone was once a default SphereMesh
# (4 224 triangles); a whole person now costs a quarter of that.

func _tris(mi: MeshInstance3D) -> int:
	return mi.mesh.get_faces().size() / 3


func test_a_person_is_budget_sized() -> void:
	var av: Node3D = (load("res://scenes/Avatar.tscn") as PackedScene).instantiate()
	add_child(av)
	var total: int = 0
	var surfaces: int = 0
	for part: String in ["Head", "Body", "LeftHand", "RightHand"]:
		var mi: MeshInstance3D = av.get_node(part)
		total += _tris(mi)
		surfaces += mi.mesh.get_surface_count()
	gut.p("triangles of one person: %d" % total)
	assert_lte(total, 1100, "head, body and hands")
	assert_eq(surfaces, 4, "one draw call each")
	assert_lte(_tris(av.get_node("Head/VoiceIndicator") as MeshInstance3D), 80, "voice dot")
	av.queue_free()


# Two people of the same look share meshes; nobody shares a material, since each fades alone.
func test_parts_share_a_material_and_people_share_meshes() -> void:
	var people: Array[Node3D] = []
	for i: int in 2:
		var av: Node3D = (load("res://scenes/Avatar.tscn") as PackedScene).instantiate()
		add_child_autofree(av)
		av.set_avatar_identity("A", "did:nostr:" + "a".repeat(64), 1)
		people.append(av)
	for part: String in ["Body", "LeftHand", "RightHand"]:
		assert_same(people[0].get_node(part).material_override, people[0].get_node("Head").material_override)
		assert_same(people[0].get_node(part).mesh, people[1].get_node(part).mesh)
	assert_not_same(people[0].get_node("Head").material_override, people[1].get_node("Head").material_override)
