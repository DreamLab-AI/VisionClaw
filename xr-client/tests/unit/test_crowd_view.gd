extends "res://addons/gut/test.gd"

# People and agents drawn with one call for each part (scripts/crowd_view.gd).

const CrowdView := preload("res://scripts/crowd_view.gd")
const PersonLook := preload("res://scripts/person_look.gd")
const AgentRole := preload("res://scripts/agent_role.gd")

var view: Node3D


func before_each() -> void:
	view = add_child_autofree(CrowdView.new())


func _person(i: int, at: Vector3) -> Node3D:
	var av: Node3D = add_child_autofree((load("res://scenes/Avatar.tscn") as PackedScene).instantiate())
	av.set_avatar_identity("P%d" % i, "did:nostr:%064x" % i, av.Proof.SERVER)
	av.apply_pose(at, Quaternion.IDENTITY, true, true)
	av.set_lod_level(0)
	return av


func _agent(i: int, at: Vector3) -> Node3D:
	var agent: Node3D = add_child_autofree((load("res://scenes/AgentAvatar.tscn") as PackedScene).instantiate())
	agent.set_work_identity("coder %d" % i)
	agent.set_role(AgentRole.role_keys()[i % 6])
	agent.set_aim(Vector3.RIGHT)
	agent.position = at
	agent._process(0.0)
	return agent


# What the engine was last told of `part`. Without a renderer it keeps none of it; that it does with
# one is a check of perf/shipping_scene.gd.
func _part(part: String) -> CrowdView.Part:
	return view._parts[part]


func test_an_empty_room_costs_nothing() -> void:
	view._process(0.0)
	assert_eq(view.draw_calls(), 0)


func test_a_crowd_costs_no_more_calls_than_a_few() -> void:
	_person(0, Vector3.ZERO)
	_agent(0, Vector3.ZERO)
	view._process(0.0)
	var few: int = view.draw_calls()
	assert_eq(few, 5, "body, hands; core, glow, frame with its pointer")
	for i: int in range(1, 20):
		_person(i, Vector3(i, 1.6, 0))
		_agent(i, Vector3(i, 1, 0))
	view._process(0.0)
	assert_eq(view.draw_calls(), few + 3, "and far people, their hands and far cores")
	assert_eq([view.count("People"), view.count("Hands"), view.count("FarPeople"), view.count("FarHands")],
			[5, 10, 15, 30])
	assert_eq([view.count("Cores"), view.count("FarCores"), view.count("Glows")], [10, 10, 20])


# Everything a body can have on show, near by and far off, solid and faded, is a call for each part.
# With one more, look at the full room of perf/shipping_scene.gd before this number grows.
func test_the_dearest_room_there_can_be() -> void:
	assert_lte(view._parts.size(), 14)


# What 64 agents and 20 people may take of the frame: with the graph and its panels it has 100,000.
func test_a_large_crowd_fits_in_the_frame() -> void:
	for i: int in 64:
		_agent(i, Vector3(i % 8, 1, -i / 8))
		if i < 20:
			_person(i, Vector3(i, 1.6, 0))
	view._process(0.0)
	var triangles: int = 0
	for part: CrowdView.Part in view._parts.values():
		triangles += part.count * part.view.multimesh.mesh.get_faces().size() / 3
	gut.p("triangles of 64 agents and 20 people: %d" % triangles)
	assert_lt(triangles, 16200)
	assert_lte(view.draw_calls(), 8)


func test_the_nearest_have_their_full_shape_and_do_not_take_turns() -> void:
	var people: Array[Node3D] = []
	for i: int in 6:
		people.append(_person(i, Vector3(0, 0, -1.0 - i)))
	view._process(0.0)
	assert_eq([_part("People").count, _part("FarPeople").count], [5, 1])
	assert_eq(_part("FarPeople").ats[0].origin.z, -6.0)
	people[5].apply_pose(Vector3(0, 0, -4.9), Quaternion.IDENTITY, true, true)
	people[5]._ease(1.0)
	view._process(1.0)
	assert_eq(_part("FarPeople").ats[0].origin.z, people[5].head_position().z, "hardly nearer than the fifth")
	people[5].apply_pose(Vector3(0, 0, -2.0), Quaternion.IDENTITY, true, true)
	people[5]._ease(1.0)
	view._process(1.0)
	assert_eq(_part("FarPeople").ats[0].origin.z, people[4].head_position().z, "much nearer")


# The shader hangs the body under the head and turns it by what it is told here.
func test_a_body_faces_with_its_person_near_by_and_far_off() -> void:
	var near: Node3D = _person(0, Vector3(0, 0, -1))
	for i: int in range(1, 5):
		_person(i, Vector3(0, 0, -1))
	var far: Node3D = _person(7, Vector3(0, 0, -9))
	for one: Node3D in [near, far]:
		one.apply_pose(one.head_position(), Quaternion(Vector3.UP, 1.0), true, true)
		one._ease(1.0)
	view._process(0.0)
	for one: Array in [[near, "People"], [far, "FarPeople"]]:
		var mark: Color = _part(one[1]).marks[0]
		var right := Vector3(mark.g, 0.0, mark.b)
		assert_almost_eq(right, one[0].body.global_basis.x, Vector3.ONE * 0.001)
		assert_almost_eq(Vector3(-right.z, 0.0, right.x), one[0].body.global_basis.z, Vector3.ONE * 0.001, "as person_common.gdshaderinc has it")
	assert_eq([_part("FarHands").marks[0].g, _part("FarHands").marks[1].g], [1.0, 0.0], "left, right")


func test_a_far_agent_is_a_disc_as_large_as_the_ball_with_its_frame_whole() -> void:
	for i: int in 10:
		_agent(0, Vector3(0, 0, -1))
	var far: Node3D = _agent(1, Vector3(0, 0, -9))
	view._process(0.0)
	assert_eq(_part("FarCores").count, 1)
	assert_almost_eq(_part("FarCores").ats[0].basis.x.length(), CrowdView.CORE_RADIUS * 2.0 * far.body_scale() * far.core.scale.x, 0.0001)
	assert_eq(_part("Frames").count, 10 * AgentRole.struts(AgentRole.role_keys()[0]).size() + AgentRole.struts(far.role()).size() + 11, "and a pointer each")
	assert_eq(_part("Frames").marks[_part("Frames").count - 1].r, 10.0)
	far.position.z = -0.3
	view._process(1.0)
	assert_almost_eq(_part("Cores").ats[9].origin.z, -0.3, 0.001, "it has its ball back")


func test_each_person_keeps_their_place_colour_and_mark() -> void:
	var people: Array[Node3D] = [_person(3, Vector3(1, 1.6, -2)), _person(4, Vector3(-1, 1.7, -3))]
	view._process(0.0)
	var heads: CrowdView.Part = _part("People")
	for i: int in 2:
		assert_almost_eq(heads.ats[i].origin, people[i].head_position(), Vector3.ONE * 0.001)
		var look: Vector2i = PersonLook.of_key("did:nostr:%064x" % (3 + i))
		assert_eq(heads.inks[i], PersonLook.COLOURS[look.x])
		assert_eq(heads.marks[i].r, float(look.y))


func test_somebody_too_close_is_drawn_faded_and_then_not_at_all() -> void:
	var near: Node3D = _person(1, Vector3.ZERO)
	_person(2, Vector3(0, 1.6, -3))
	near.set_viewer_distance(0.7)
	view._process(0.0)
	assert_eq(_part("People").count, 1)
	assert_eq(_part("PeopleFaded").count, 1)
	assert_between(_part("PeopleFaded").inks[0].a, 0.1, 0.9)
	var frames: CrowdView.Part = _part("Frames")
	assert_eq(frames.count, AgentRole.RING_SEGMENTS, "a ring on the floor")
	assert_eq(frames.marks[0].g, float(CrowdView.Kind.ROUND_HOOP))
	var mat: ShaderMaterial = view.get_node("Frames").material_override
	var at: Vector3 = near.near_ring.global_position
	assert_almost_eq(mat.get_shader_parameter("places")[0], Vector4(at.x, at.y, at.z, 1.0), Vector4.ONE * 0.001)
	assert_eq(mat.get_shader_parameter("tints")[0], PersonLook.COLOURS[near.look().x])
	near.set_viewer_distance(0.2)
	view._process(0.0)
	assert_eq(view.count("People"), 1, "only the other")
	assert_eq(frames.count, AgentRole.RING_SEGMENTS, "the ring stays")


func test_a_dot_is_over_whoever_speaks_near_by_and_far_off() -> void:
	for i: int in 7:
		_person(i, Vector3(0, 1.6, -1 - i))
	view._process(0.0)
	assert_eq(view.count("Glows"), 0)
	for speaks: Node3D in get_tree().get_nodes_in_group(CrowdView.PEOPLE).slice(5):
		speaks.set_speaking(true)
	view._process(0.0)
	var glows: CrowdView.Part = _part("Glows")
	assert_eq(glows.count, 2)
	assert_eq([glows.inks[0], glows.marks[0].r], [Color.WHITE, 2.0], "a disc and no halo")
	var last: Node3D = get_tree().get_nodes_in_group(CrowdView.PEOPLE)[6]
	assert_almost_eq(glows.ats[1].origin, last.voice_indicator.global_position, Vector3.ONE * 0.001)
	assert_almost_eq(glows.ats[1].basis.x.length(), CrowdView.DOT_M, 0.0001)


func test_each_agent_keeps_its_place_colour_frame_and_size() -> void:
	var a: Node3D = _agent(0, Vector3(1, 1, -2))
	var b: Node3D = _agent(2, Vector3(-1, 1, -1))
	b.set_display_state(1)
	b.set_viewer_distance(1.0)
	view._process(0.0)
	var struts: int = AgentRole.struts("architect").size() + 1   # and the pointer
	var frames: CrowdView.Part = _part("Frames")
	assert_eq(frames.count, struts + AgentRole.struts("coder").size() + 1)
	assert_eq([frames.marks[0].r, frames.marks[struts].r], [0.0, 1.0], "whose strut it is")
	var mat: ShaderMaterial = view.get_node("Frames").material_override
	var place: Vector4 = mat.get_shader_parameter("places")[1]
	assert_almost_eq(place, Vector4(-1, 1, -1, b.body_scale()), Vector4.ONE * 0.001)
	assert_lt(b.body_scale(), 1.0)
	assert_eq(mat.get_shader_parameter("tints")[0], AgentRole.color_of(a.role()))
	assert_true(view.get_node("Frames").custom_aabb.has_point(a.position))
	assert_true(view.get_node("Frames").custom_aabb.has_point(b.position))


# One entry of the frames' shader turns the pointer, which is a strut like the others.
func test_a_pointer_points_where_the_agent_works_and_is_away_when_it_does_not() -> void:
	var a: Node3D = _agent(1, Vector3(0, 0, -2))
	var b: Node3D = _agent(2, Vector3(1, 0, -2))
	view._process(0.0)
	var frames: CrowdView.Part = _part("Frames")
	var hoop: int = AgentRole.RING_SEGMENTS
	assert_eq([frames.marks[0].g, frames.marks[hoop].g, frames.marks[hoop + 1].g],
			[float(CrowdView.Kind.HOOP), float(CrowdView.Kind.POINTER), float(CrowdView.Kind.BAR)])
	assert_eq(frames.marks[hoop].r, 0.0, "whose it is")
	assert_almost_eq(frames.ats[hoop].origin.y, a.pointer.position.length(), 0.0001)
	assert_almost_eq(frames.ats[hoop].basis.y.length(), a.POINTER_LENGTH, 0.0001)
	var mat: ShaderMaterial = view.get_node("Frames").material_override
	assert_almost_eq(mat.get_shader_parameter("aims")[0], Vector4(1, 0, 0, 1), Vector4.ONE * 0.001)
	var was: Array[Transform3D] = frames.ats.duplicate()
	a.set_aim(Vector3(0, 0, -3))
	b.set_aim(Vector3.ZERO)
	for agent: Node3D in [a, b]:
		agent._process(0.0)
	view._process(0.0)
	assert_almost_eq(mat.get_shader_parameter("aims")[0], Vector4(0, 0, -1, 1), Vector4.ONE * 0.001, "an aim that changes alone is told")
	assert_eq(mat.get_shader_parameter("aims")[1], Vector4.ZERO)
	assert_eq(frames.ats, was, "nothing is laid out again for it")


func test_a_resting_agent_is_faded_whole_and_one_not_there_yet_is_not_drawn() -> void:
	var agent: Node3D = _agent(0, Vector3.ZERO)
	agent.set_alpha(0.3)
	view._process(0.0)
	for part: String in ["Cores", "Frames"]:
		assert_eq(_part(part).count, 0, part)
		assert_gt(_part(part + "Faded").count, 0, part)
	agent.set_alpha(0.0)
	view._process(0.0)
	assert_eq(view.draw_calls(), 0)


func test_those_behind_the_wearer_cost_nothing() -> void:
	var cam: Camera3D = add_child_autofree(Camera3D.new())
	cam.make_current()
	# In front, at the corner of the view, beside, behind, and one the wearer stands in.
	for at: Vector3 in [Vector3(0, 0, -2), Vector3(1.8, 1.2, -1.1), Vector3(4, 0, 0), Vector3(0, 0, 4), Vector3(0, 0, 0.1)]:
		_person(1, at)
		_agent(1, at)
	view._process(0.0)
	assert_eq([view.count("People"), view.count("Cores")], [3, 3])


# Moving about must not lay the struts out again: only the entries in the shader change.
func test_frames_are_laid_out_only_when_the_agents_change() -> void:
	var a: Node3D = _agent(0, Vector3.ZERO)
	_agent(1, Vector3(1, 0, 0))
	view._process(0.0)
	var was: Array[Transform3D] = _part("Frames").ats.duplicate()
	a.position = Vector3(5, 0, 5)
	view._process(0.0)
	assert_eq(_part("Frames").ats, was)
	a.set_role("tester")
	view._process(0.0)
	assert_ne(_part("Frames").ats, was)


func test_hidden_people_and_agents_are_not_drawn() -> void:
	_person(1, Vector3.ZERO).visible = false
	_agent(1, Vector3.ZERO).visible = false
	view._process(0.0)
	assert_eq(view.draw_calls(), 0)


func test_the_shader_has_an_entry_for_every_frame() -> void:
	var code: String = FileAccess.get_file_as_string("res://materials/agent_frame_common.gdshaderinc")
	assert_string_contains(code, "AGENTS = %d;" % (CrowdView.MAX_FRAMES + CrowdView.MAX_RINGS))


func test_a_figure_has_no_triangles_without_area() -> void:
	for part: String in ["Cores", "People", "Hands", "FarPeople", "FarHands", "Frames"]:
		var f: PackedVector3Array = view.get_node(part).multimesh.mesh.get_faces()
		assert_gt(f.size(), 0)
		for i: int in range(0, f.size(), 3):
			assert_gt((f[i + 1] - f[i]).cross(f[i + 2] - f[i]).length(), 0.0)


func test_those_who_leave_and_come_back_are_where_they_are_now() -> void:
	var agents: Array[Node3D] = []
	for i: int in 12:                    # more than room is first made for
		agents.append(_agent(i, Vector3(i, 1.6, 0)))
	view._process(0.0)
	agents[0].visible = false
	agents[11].position.x = 3.5
	view._process(0.0)
	assert_almost_eq(_part("Glows").ats[0].origin, agents[1].position, Vector3.ONE * 0.05, "the rest move up")
	agents[0].visible = true
	view._process(0.0)
	assert_eq(_part("Glows").count, 12)
	for i: int in 12:
		assert_almost_eq(_part("Glows").ats[i].origin, agents[i].position, Vector3.ONE * 0.05)


func test_faded_agents_come_farthest_first_whoever_moves() -> void:
	var cam: Camera3D = add_child_autofree(Camera3D.new())
	cam.make_current()
	var a: Node3D = _agent(0, Vector3(0, 0, -2))
	var b: Node3D = _agent(1, Vector3(0, 0, -3))
	for agent: Node3D in [a, b]:
		agent.set_alpha(0.3)
	view._process(0.0)
	assert_eq(_part("CoresFaded").ats[0].origin.z, -3.0)
	b.position.z = -1.0
	view._process(0.0)
	assert_eq(_part("CoresFaded").ats[0].origin.z, -2.0)


# Only what changed is told to the engine, so a change that comes alone must count as one.
func test_a_glow_that_changes_alone_is_told() -> void:
	var agent: Node3D = _agent(0, Vector3(0, 0, -2))
	view._process(0.0)
	agent._core_glow = 2.0
	view._process(0.0)
	assert_eq(_part("Cores").marks[0].r, 2.0)


func test_a_fade_that_changes_alone_reaches_the_frame_of_one_that_stands_still() -> void:
	var agent: Node3D = _agent(0, Vector3(0, 0, -2))
	agent.set_alpha(0.3)
	view._process(0.0)
	agent.set_alpha(0.6)
	view._process(0.0)
	var mat: ShaderMaterial = view.get_node("FramesFaded").material_override
	assert_almost_eq(mat.get_shader_parameter("tints")[0].a, 0.6, 0.001)
