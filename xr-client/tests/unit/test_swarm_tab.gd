extends "res://addons/gut/test.gd"

# The Agents place: who waits for the wearer first, in words. Each agent's row goes to it
# ("teleport:<wire id>": agent ids are node ids); a decision's row opens its card.

const AgentsPages := preload("res://scripts/hud_agents_pages.gd")


func _make_hud() -> Node3D:
	var hud: Node3D = (load("res://scenes/HUD.tscn") as PackedScene).instantiate()
	add_child_autofree(hud)
	await get_tree().process_frame
	return hud


func _rows(hud: Node3D) -> Array:
	return hud.agents_pages.list.get_children().map(func(b: Button) -> Array: return [b.text.get_slice("\n", 0), b.state_text()])


func test_no_agents_is_said_in_words() -> void:
	var hud: Node3D = await _make_hud()
	hud.set_swarm_roster([])
	assert_eq(_rows(hud), [])
	assert_eq(hud.agents_pages.summary.text, "No agents are at work.")


func test_those_who_wait_come_first_then_the_silent_then_the_working() -> void:
	var hud: Node3D = await _make_hud()
	hud.set_swarm_roster([
		{"id": 1, "name": "Done", "status": 3, "target": "", "task": ""},
		{"id": 2, "name": "Work", "status": 1, "target": "Auth", "task": "reading spec"},
		{"id": 3, "name": "Quiet", "status": 4, "target": "", "task": "no word for 12 min"},
		{"id": 4, "name": "Stuck", "status": 2, "target": "", "task": ""},
		{"id": 5, "name": "", "status": 0, "target": "", "task": ""},
		{"id": 6, "name": "Work too", "status": 1, "target": "", "task": ""}])
	hud.list_case("c1", "Deploy?")
	assert_eq(_rows(hud), [["Deploy?", "⚠ Waits for you"], ["Stuck", "⚠ Blocked"], ["Quiet", "no word for 12 min"],
			["Work", "Working"], ["Work too", "Working"], ["Agent 5", "Idle"], ["Done", "Done"]])
	assert_string_contains((hud.agents_pages.list.get_child(2) as Button).text, "may be waiting for its user")
	assert_string_contains((hud.agents_pages.list.get_child(3) as Button).text, "reading spec, at “Auth”")
	# The silent one only may be waiting: it is not counted as one that is.
	assert_eq((hud.get_node("HudViewport/HudControl/Root/TabBar/Place_agents") as Button).text, "Agents ⚠ 2")
	assert_eq(hud.agents_pages.summary.text, "6 agents, 2 wait for you")


func test_a_notice_about_the_agents_moves_no_row_and_fits_the_page() -> void:
	var hud: Node3D = await _make_hud()
	var rows: Array = []
	for i: int in 9:
		rows.append({"id": i + 1, "name": "A%d" % i, "status": 1, "target": "", "task": ""})
	hud.set_swarm_roster(rows)
	hud.show_page("agents")
	await get_tree().process_frame
	await get_tree().process_frame
	var row: Control = hud.agents_pages.list.get_child(0)
	var was: Rect2 = row.get_global_rect()
	hud.set_agents_notice("Agents as of 2026-12-24 23:02, source not answering")
	await get_tree().process_frame
	await get_tree().process_frame
	assert_eq(row.get_global_rect(), was)
	var line: Control = hud.agents_pages.notice
	assert_true(line.is_visible_in_tree())
	assert_true(hud._tabs_host.get_global_rect().encloses(line.get_global_rect()), "it is all on the page")
	hud.set_agents_notice("")
	assert_false(line.visible)


func test_a_row_goes_to_the_agent_or_opens_the_card() -> void:
	var hud: Node3D = await _make_hud()
	watch_signals(hud)
	hud.set_swarm_roster([{"id": 7, "name": "Planner", "status": 1, "target": "Auth", "task": ""}])
	(hud.agents_pages.list.get_child(0) as Button).pressed.emit()
	assert_signal_emitted_with_parameters(hud, "control_pressed", ["teleport:7"])
	hud.list_case("c1", "Deploy?")
	assert_false(hud.decisions.is_open(), "a case in the list opens nothing by itself")
	(hud.agents_pages.list.get_child(0) as Button).pressed.emit()
	assert_true(hud.decisions.is_open())
	hud.decisions.put_off()
	assert_eq(_rows(hud).size(), 2, "put off, it goes on waiting")
	hud.forget_case("c1")
	assert_eq(_rows(hud).size(), 1, "decided, here or elsewhere, it is gone")
	assert_eq((hud.get_node("HudViewport/HudControl/Root/TabBar/Place_agents") as Button).text, "Agents")
