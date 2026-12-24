extends "res://addons/gut/test.gd"

# M3 agent lifecycle + M2 case routing in GraphScene (PRD-023 WP-9). Agents are
# distinct from human presence peers: spawned onto the proxemics arc, keyed by
# did:nostr, and carrying broker cases to the HUD intervention panel. The live
# 0x44 agent-presence wire and broker:new_case egress on the Godot socket are
# the named pending integration points; these drive the scene-side surface the
# wire will feed.


func _make_scene() -> Node3D:
	var packed: PackedScene = load("res://scenes/GraphScene.tscn")
	var scene: Node3D = packed.instantiate()
	add_child(scene)
	await get_tree().process_frame
	return scene


func test_spawn_agent_adds_child_to_agent_spawner():
	var scene: Node3D = await _make_scene()
	var spawner: Node3D = scene.get_node("AgentsRoot/AgentSpawner")
	var before := spawner.get_child_count()
	scene.spawn_agent("agent_1", "Planner", "did:nostr:" + "a".repeat(64), false)
	await get_tree().process_frame
	assert_eq(spawner.get_child_count(), before + 1, "spawning an agent adds a child to AgentSpawner")
	assert_true(scene._agents.has("agent_1"), "agent tracked by id")
	scene.queue_free()
	await get_tree().process_frame


func test_spawn_agent_is_idempotent():
	var scene: Node3D = await _make_scene()
	var spawner: Node3D = scene.get_node("AgentsRoot/AgentSpawner")
	scene.spawn_agent("agent_dup", "A", "did:nostr:" + "b".repeat(64), false)
	await get_tree().process_frame
	var after_first := spawner.get_child_count()
	scene.spawn_agent("agent_dup", "A", "did:nostr:" + "b".repeat(64), false)
	await get_tree().process_frame
	assert_eq(spawner.get_child_count(), after_first, "re-spawning the same id is a no-op")
	scene.queue_free()
	await get_tree().process_frame


func test_despawn_agent_removes_child():
	var scene: Node3D = await _make_scene()
	var spawner: Node3D = scene.get_node("AgentsRoot/AgentSpawner")
	scene.spawn_agent("agent_2", "Coder", "did:nostr:" + "c".repeat(64), false)
	await get_tree().process_frame
	var count_after_join := spawner.get_child_count()
	scene.despawn_agent("agent_2")
	await get_tree().process_frame
	await get_tree().process_frame  # queue_free is deferred
	assert_eq(spawner.get_child_count(), count_after_join - 1, "despawn removes the child")
	assert_false(scene._agents.has("agent_2"), "agent untracked after despawn")
	scene.queue_free()
	await get_tree().process_frame


func test_agent_case_publishes_count_and_state():
	var scene: Node3D = await _make_scene()
	scene.spawn_agent("agent_3", "Reviewer", "did:nostr:" + "d".repeat(64), false)
	await get_tree().process_frame
	scene.set_agent_case("agent_3", "case-9", "approve the enrichment")
	assert_true(scene._agent_cases.has("agent_3"), "case tracked against the agent")
	# The agent transitions toward awaiting-approval (a real Rust signal ordinal).
	var agent: Node3D = scene._agents["agent_3"]
	await get_tree().process_frame
	assert_eq(agent.activity(), 2, "an open case drives the agent to awaiting-approval")
	scene.clear_agent_case("agent_3")
	assert_false(scene._agent_cases.has("agent_3"), "clearing the case untracks it")
	scene.queue_free()
	await get_tree().process_frame


func test_selecting_an_agent_with_a_case_opens_the_panel():
	var scene: Node3D = await _make_scene()
	scene.spawn_agent("agent_4", "Judge", "did:nostr:" + "e".repeat(64), true)
	await get_tree().process_frame
	scene.set_agent_case("agent_4", "case-11", "merge decision")
	var agent: Node3D = scene._agents["agent_4"]
	var handle: int = agent.get_meta("handle")
	# Simulate the arbiter resolving this agent (the wire the Rust selection
	# signal drives on-device).
	scene._on_selection_made(handle, "did:nostr:" + "e".repeat(64), 0)
	await get_tree().process_frame
	var panel: PanelContainer = scene.hud.get_node("HudViewport/HudControl/InterventionPanel")
	assert_true(panel.visible, "selecting an agent with an open case opens the intervention panel")
	scene.queue_free()
	await get_tree().process_frame


func _say(scene: Node3D, at: int, payload: String) -> void:
	var text: PackedByteArray = payload.to_utf8_buffer()
	var b := PackedByteArray()
	b.resize(20)
	b.encode_u8(0, 0x23)
	b.encode_u16(1, 1)
	b.encode_u16(3, 15 + text.size())
	b.encode_u32(5, 0x80000007)
	b.encode_u32(9, 42)
	b.encode_u32(14, at)
	b.append_array(text)
	scene._binary_client.ingest(b)
	scene._reconcile_embodiment()
	scene._update_agents(0.02)


# ADR-2266: nobody knows that a silent agent works, so nothing about it may say so.
func test_an_agent_not_heard_from_says_for_how_long_instead_of_its_task() -> void:
	var scene: Node3D = await _make_scene()
	scene.set_physics_process(false)
	(scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).current = true
	_say(scene, 1000, '{"intent":"Which gate?","name":"coder 1","state":"working"}')
	for i: int in 700:
		scene._update_agents(0.02)
	var agent: Node3D = scene._agents["agent_7"]
	assert_eq(agent.activity(), 1)
	_say(scene, 2000, '{"intent":"Which gate?","name":"coder 1","state":"working","quiet_s":725}')
	assert_eq(agent.badge.text, "CO  coder 1\nno word for 12 min")
	assert_eq(agent.activity(), 5)
	assert_eq(scene._effects.ring_count(), 0, "no ring of work on its node")
	assert_eq(agent.role(), "coder")
	_say(scene, 3000, '{"intent":"Gate 3"}')
	assert_eq(agent.activity(), 1, "at work at once")
	assert_eq(scene._effects.ring_count(), 1)
	assert_false(agent.badge.text.contains("no word"))
	scene.queue_free()
	await get_tree().process_frame


# Two agents in one line of sight: neither badge may lie on the other, and the one pointed at has
# its own place at once (ADR-2268).
func test_badges_in_one_line_of_sight_make_room_for_each_other() -> void:
	var scene: Node3D = await _make_scene()
	var cam: XRCamera3D = scene.get_node("XROrigin3D/XRCamera3D")
	cam.current = true
	cam.global_transform = Transform3D(Basis.IDENTITY, Vector3(0, 1.6, 0))
	for i: int in 2:
		scene.spawn_agent("a%d" % i, "Agent %d" % i, "did:nostr:%064x" % (i + 1), true)
	var agents: Array = [scene._agents["a0"], scene._agents["a1"]]
	var place := func(times: int) -> void:
		for i: int in times:
			for k: int in 2:
				agents[k].global_position = Vector3(0.9 + 0.25 * k, 1.6, -1.6 - 0.6 * k)
				agents[k].set_viewer_distance(cam.global_position.distance_to(agents[k].global_position))
				agents[k].set_feature_mask(5)
			scene._give_badges_room(cam.global_transform, 0.1)
	place.call(2)
	assert_eq(scene._badge_room.place_of("a0").choice, 0, "the nearer one stands where it is")
	assert_ne(scene._badge_room.place_of("a1").choice, 0)
	# Look at the farther one: the first is out of the way.
	cam.look_at(Vector3(1.15, 1.6, -2.2))
	place.call(8)
	assert_eq(scene._looked_at, "a1")
	assert_eq(scene._badge_room.place_of("a1").choice, 0, "the one looked at comes first")
	assert_ne(scene._badge_room.place_of("a0").choice, 0)
	assert_true(agents[1].badge.no_depth_test, "and no node hides it")
	assert_false(agents[0].badge.no_depth_test)
	var rects: Array[Rect2] = scene._name_rects(cam.global_transform)
	assert_between(rects.size(), 1, 2, "node titles keep clear of the badges on show")
	scene.queue_free()
	await get_tree().process_frame


# An agent that needs its user is to be seen first.
func test_a_blocked_agent_stays_blocked_and_its_badge_goes_first() -> void:
	var scene: Node3D = await _make_scene()
	scene.set_physics_process(false)
	(scene.get_node("XROrigin3D/XRCamera3D") as XRCamera3D).current = true
	_say(scene, 1000, '{"intent":"Which gate?","name":"coder 1","state":"blocked"}')
	for i: int in 700:
		scene._update_agents(0.02)
	var agent: Node3D = scene._agents["agent_7"]
	_say(scene, 2000, '{"name":"coder 1","state":"working","blocked":true}')
	assert_eq(agent.activity(), 2, "amber, and still after a keep-alive")
	assert_eq(agent._badge_second, "Which gate?", "with what it asks")
	scene._badge_clock = INF
	scene._update_agents(0.02)
	assert_true(agent.badge.no_depth_test, "no node hides it")
	_say(scene, 3000, '{"intent":"Gate 3"}')
	assert_eq(agent.activity(), 1)
	scene.queue_free()
	await get_tree().process_frame
