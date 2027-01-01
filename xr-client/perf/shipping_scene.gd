extends SceneTree
## Draw calls and triangles of the scene that ships (PRD-008: 50 calls, 100 000 triangles).
##
## benchmark_scene.tscn builds its own small scene; this loads the real GraphScene and fills
## it: three volumes, the panel, the memory cloud, people, agents, labels, edges and the voice
## card, and what somebody at work in it adds: both bare hands with their rays, a selected node
## with its marks, the ring round the node pointed at, the marks of two people at desks, the open
## menu, an open palm with its hint, a line in the view, and the clusters' hulls. Data goes in
## through the doors the network uses. Nothing connects anywhere.
##
##   godot --path xr-client --rendering-driver opengl3 --xr-mode off --audio-driver Dummy \
##     --resolution 1104x960 --script perf/shipping_scene.gd -- shots=/some/folder
##
## It needs a window (any GL, software too: Xvfb and llvmpipe will do); --headless draws nothing
## and exits 2. Every view is measured with the panel redrawing, its dearest frame. Exit code 1
## when a view takes more than MAX_CALLS or 100,000 triangles, or when the scene's own allocator
## says it is over budget (frame_budget_pass.gd), which it does from 95,000 triangles. A view that
## is meant to go over MAX_CALLS is named in OVER_BY_DESIGN. Every view is measured three times: with a
## few people and agents, with a crowd of them, and with a full room, which has limits of its own
## (FULL_ROOM). The counts are the renderer's and hold for the headset, where
## multiview draws both eyes in one call; the frame time printed is this machine's and says
## nothing about a headset.
##
## key=value after `--`: knowledge, ontology, codescape (nodes), memory_rows, avatars, agents,
## crowd_avatars, crowd_agents, full_avatars, full_agents (0 agents: no such case), desks, in_use=0 (without hands,
## selection and menu), route=1 (also a query route through the cloud), shots=<folder> (a PNG of
## each view).

const Benchmark := preload("res://perf/benchmark.gd")
const CrowdView := preload("res://scripts/crowd_view.gd")
const FakeHand := preload("res://tests/fixtures/fake_hand.gd")
const RESULT_MARKER := "[XR_SHIPPING_RESULT]"
const DT := 1.0 / 90.0
## Calls kept free for what this scene does not hold: controllers' models, a fault's notice.
const SPARE_CALLS := 4
const MAX_CALLS: int = Benchmark.MAX_DRAW_CALLS - SPARE_CALLS
## Views that may take some of the spare calls. This check shows everything at once, and the
## dearest views take 38. When something new puts one over, first see whether it can share a call
## with something drawn already. If it cannot, and is on show only for a while, name the view here with the calls it adds and the reason:
##     "panel": {"calls": 1, "why": "the ring round the chosen node, while its menu is open"}
## Nothing else in that view gets more room, no other view does, and 50 is still the end. What is
## always on show does not belong here: something else has to give up its call. MAX_CALLS stays.
const OVER_BY_DESIGN := {}
## The most a room is made for, with one of the people speaking and FINISHED of the agents faded, in
## the views whose names begin so. Each view's limit in calls is what was measured and one more, so that
## a saving that is lost shows here and not only when the headset's 50 are reached. ALL_AT_ONCE is the
## dearest of them with what comes on top now and then: agents with a gaze cone, faded agents with a
## pointer, the name of the memory pointed at, and a query's route through the cloud.
## In triangles the scene's allocator is over its own 95 000 here, and that is no failure: it has
## given the graph its least already, and what is over is the reserve it keeps for other layers. The
## limit is what was first measured, 94 706, and a margin for a name or a panel more. The budget
## itself is 100 000.
const FULL_ROOM := {"prefix": "full-", "triangles": 97_000,
	"calls": {"overview": 42, "panel": 44, "knowledge": 47, "ontology": 37, "codescape": 39, "all": 50}}
const ALL_AT_ONCE := "all"
const FINISHED := 8
## Quest 3: about 110 by 96 degrees an eye, so every volume that can be seen is counted.
const FOV_DEG := 96.0
## Drawn frames before counting, and scene steps to each: the budget pass holds its peaks for
## 2 s of steps, and a software renderer draws few frames.
const SETTLE_FRAMES := 80
const SETTLE_STEPS := 4
const MEASURE_FRAMES := 20
## The longest to wait after that for hulls that a tighter view before this one had cut. They come
## back when there has been room for 8 s, or 16 (MORE_AFTER_SEC in graph_parity.gd).
const HULLS_WAIT_SEC := 25.0
const KNOWLEDGE_FLAG := 0x40000000
const ONTOLOGY_FLAG := 0x04000000
const AGENT_FLAG := 0x80000000
const TITLES: Array[String] = ["Violet Gate", "Distributed Ledger Settlement", "Harbour Wall", "Whelk Reasoner",
	"Spatial Anchors", "Provenance", "Federated Learning of Edge Models", "Agent"]

var opts := {"knowledge": 1500, "ontology": 6000, "codescape": 5600, "memory_rows": 6000,
	"avatars": 2, "agents": 4, "crowd_avatars": 5, "crowd_agents": 10, "full_avatars": 20, "full_agents": 64, "desks": 2, "in_use": 1, "route": 0, "shots": ""}
var scene: Node3D = null
var eye: XRCamera3D = null
var _tick_ms := PackedFloat32Array()
var _frame: int = 0
var _hands: Array[FakeHand] = []
var _seen := {}                          # what of the scene in use was drawn in the view measured
var _people: int = 0                     # in the room now
var _working: int = 0                    # agents, likewise
var _finished: int = 0                   # and those of them that are done
var _talking: int = 0                    # agents of the conversation layer, with their cones
var _aim: Node3D = null                  # points at a memory, while everything is on show


func _initialize() -> void:
	for arg: String in OS.get_cmdline_user_args():
		var kv := arg.trim_prefix("--").split("=", true, 1)
		if kv.size() == 2 and opts.has(kv[0]):
			opts[kv[0]] = kv[1] if opts[kv[0]] is String else int(kv[1])
	run.call_deferred()


func run() -> void:
	if DisplayServer.get_name() == "headless":
		push_error("shipping_scene: --headless draws nothing to count; give it a window")
		quit(2)
		return
	if not ClassDB.class_exists("BinaryProtocolClient"):
		push_error("shipping_scene: the gdext library is not loaded")
		quit(2)
		return
	# The discard port of this machine: the scene must not find a real server.
	OS.set_environment("XR_BACKEND_WS", "ws://127.0.0.1:9")
	scene = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	root.add_child(scene)
	current_scene = scene
	await process_frame
	scene.set_physics_process(false)     # stepped here, so a slow renderer skips nothing
	scene._start.settle()
	for conn: Node in scene._conns.values():
		conn.close()
	# A lost room connection empties the room, so there is none to lose.
	scene._presence_client.close()
	scene._presence_client = null
	_fill_graphs()
	_fill_memory()
	eye = scene.get_node("XROrigin3D/XRCamera3D")
	eye.current = true
	eye.fov = FOV_DEG
	var views := {}
	await _measure_views("", int(opts["avatars"]), int(opts["agents"]), views)
	if int(opts["crowd_agents"]) > 0:
		await _measure_views("crowd-", int(opts["crowd_avatars"]), int(opts["crowd_agents"]), views)
	if int(opts["full_agents"]) > 0:
		await _measure_views(FULL_ROOM["prefix"], int(opts["full_avatars"]), int(opts["full_agents"]), views, FINISHED)
		await _measure_all_at_once(views)
	var report := verdict(views)
	report["opts"] = opts
	report["parts"] = await _parts()
	_tick_ms.sort()
	report["scene_tick_ms_p50_this_machine"] = Benchmark._percentile(_tick_ms, 0.5)
	print("%s=%s" % [RESULT_MARKER, JSON.stringify(report)])
	var code: int = 0 if report["pass"] else 1
	for h: FakeHand in _hands:
		h.remove()
	scene.queue_free()
	await process_frame
	quit(code)


# Every view with that many people and agents in the room, into `views`. With `finished` agents that
# are done, one of the people speaks.
func _measure_views(prefix: String, people: int, agents: int, views: Dictionary, finished: int = 0) -> void:
	_people = people
	_working = agents
	_finished = finished
	_fill_people()
	_feed_agents()
	for view: String in ["overview", "panel", "knowledge", "ontology", "codescape"]:
		_stand(view)
		await _step(1)                   # a selection needs the volumes where they now are
		_use(view)
		await _step(SETTLE_FRAMES, SETTLE_STEPS)
		var waited: float = 0.0
		while int(opts["in_use"]) != 0 and not _hulls_as_there_is_room() and waited < HULLS_WAIT_SEC:
			await _step(1, SETTLE_STEPS)
			waited += root.get_process_delta_time()
		var found: Dictionary = await _measure(view)
		found["waited_for_hulls_s"] = snappedf(waited, 0.1)
		await _note(prefix + view, found, views)


func _note(key: String, found: Dictionary, views: Dictionary) -> void:
	views[key] = found
	if String(opts["shots"]) != "":
		await RenderingServer.frame_post_draw
		root.get_texture().get_image().save_png(String(opts["shots"]).path_join("shipping-%s.png" % key))
	print("SHIPPING %s %s" % [key, JSON.stringify(found)])


# The full room before the knowledge volume, with everything on top that is only there now and then.
func _measure_all_at_once(views: Dictionary) -> void:
	_stand("knowledge")
	await _step(1)
	_use("knowledge")
	# No feed brings an agent of this layer today; the scene draws one with its cone.
	for i: int in 2:
		scene.spawn_agent("talks-%d" % i, "Talks %d" % i, "did:nostr:%064x" % (500 + i), true)
	_talking = 2
	scene._memory_cloud.apply_query_response(Benchmark.synthetic_query_response("shipping", int(opts["memory_rows"]), 12))
	_aim = Node3D.new()
	scene.add_child(_aim)
	scene._memory_cloud.pointer = _aim
	await _step(SETTLE_FRAMES, SETTLE_STEPS)
	await _note(FULL_ROOM["prefix"] + ALL_AT_ONCE, await _measure("knowledge"), views)
	for i: int in 2:
		scene.despawn_agent("talks-%d" % i)
	_talking = 0
	scene._memory_cloud._clear_route()
	scene._memory_cloud.pointer = scene.right_controller
	_aim.queue_free()
	_aim = null


# Points at the memory nearest to a place in view, clear of the menu, and gives those done a place to
# point at, which the scene takes from them when they have left their node.
func _keep_all_at_once() -> void:
	if _aim == null:
		return
	var cloud: Node3D = scene._memory_cloud
	var way: Vector3 = (-eye.global_basis.z + eye.global_basis.x * 0.5).normalized()
	var best: float = -1.0
	for row: int in range(0, int(opts["memory_rows"]), 7):
		var to: Vector3 = cloud.world_point(row) - eye.global_position
		if to.length() > 1.0 and to.length() < cloud.HOVER_REACH_M * cloud.body_scale() and to.normalized().dot(way) > best:
			best = to.normalized().dot(way)
			_aim.look_at_from_position(eye.global_position, cloud.world_point(row))
	for agent: Node3D in scene._agents.values():
		if agent.alpha() < CrowdView.SOLID and agent.role_frame.visible:
			agent.set_aim(Vector3.RIGHT)
			agent._orient_pointer()


func _all_at_once() -> Dictionary:
	var pointing: bool = scene._agents.values().any(func(a: Node3D) -> bool:
		return a.pointer.visible and a.alpha() > 0.0 and a.alpha() < CrowdView.SOLID)
	return {"gaze cones": scene._crowd.count("GazeCones") > 0, "faded pointers": pointing,
		"a memory's name": scene._memory_cloud.hover_text() != "", "route": scene._memory_cloud.route_active()}


## The worst view against the budget. `complete` guards against passing an empty scene. `by_design`
## is as OVER_BY_DESIGN.
static func verdict(views: Dictionary, by_design: Dictionary = OVER_BY_DESIGN) -> Dictionary:
	var calls: int = 0
	var tris: int = 0
	var complete: bool = not views.is_empty()
	var over := PackedStringArray()
	var too_many := PackedStringArray()
	var too_many_tris := PackedStringArray()
	for key: String in views:
		var v: Dictionary = views[key]
		var full: bool = key.begins_with(FULL_ROOM["prefix"])
		if bool(v["caps"]["over_budget"]) and not full:
			over.append(key)
		var more: int = int(by_design.get(key, {}).get("calls", 0))
		if int(v["draw_calls"]) > (int(FULL_ROOM["calls"][key.trim_prefix(FULL_ROOM["prefix"])]) if full else mini(MAX_CALLS + more, Benchmark.MAX_DRAW_CALLS)):
			too_many.append(key)
		if int(v["triangles"]) > (int(FULL_ROOM["triangles"]) if full else Benchmark.MAX_TRIANGLES):
			too_many_tris.append(key)
		calls = maxi(calls, int(v["draw_calls"]))
		tris = maxi(tris, int(v["triangles"]))
		complete = complete and bool(v["complete"])
	return {
		"draw_calls_max": calls, "triangles_max": tris,
		"max_draw_calls": MAX_CALLS, "max_triangles": Benchmark.MAX_TRIANGLES,
		"complete": complete, "over_budget": over, "too_many_calls": too_many, "too_many_triangles": too_many_tris,
		"full_room": FULL_ROOM, "over_by_design": by_design, "views": views,
		"pass": complete and over.is_empty() and too_many.is_empty() and too_many_tris.is_empty(),
	}


func _stand(view: String) -> void:
	var middle: Vector3 = scene._volumes[&"codescape"].global_position
	eye.global_position = Vector3(0.0, 1.6, 0.0)
	eye.look_at(middle)
	scene.hud.global_position = Vector3(0.0, 1.0, 40.0)      # behind, as when it is put away
	# Edges breathe once a minute. Held at their brightest, two runs give like pictures;
	# they are drawn, and counted, the same at any brightness.
	for m: ShaderMaterial in scene._beat.pulse_materials():
		m.set_shader_parameter("breathe_depth", 0.0)
	if view == "panel":
		scene.summon_hud()
	elif scene._volumes.has(StringName(view)):
		var at: Vector3 = scene._volumes[StringName(view)].global_position
		eye.global_position = at + (eye.global_position - at).normalized() * 0.75
		eye.look_at(at)


# The wearer at work: a node selected with its neighbours marked, two people at desks with a node
# each, both hands pointing and the menu open.
func _use(view: String) -> void:
	var people: Array = []
	for i: int in int(opts["desks"]):
		people.append({"did": "did:nostr:%064x" % (100 + i), "name": "Desk %d" % (i + 1), "surface": "desk",
			"held": [3 + i], "selected": 5 + i})
	scene._show_participants(people)
	if int(opts["in_use"]) == 0:
		return
	var vid: StringName = StringName(view) if scene._volumes.has(StringName(view)) else &"knowledge"
	var conn: StringName = scene.VOLUME_BINDINGS[vid]["conn"]
	var first: int = int(opts["knowledge"]) + 1 if vid == &"ontology" else 1
	var extra: Array = []
	for i: int in 4:
		extra.append({"volume": vid, "conn": conn, "node_id": first + 1 + i})
	# Only the ontology has a phrase. Include its text cost without a local trial snapshot.
	if vid == &"ontology":
		var label: String = scene._conns[conn].client.label_of(first)
		var key: String = scene._slugify(label if label != "" else "#%d" % first)
		scene._phrase_by_page[key] = "A river carves its channel\nthrough many small changes.\n— River systems"
	scene.select_volume_node(vid, conn, first, extra)
	# Work in Codescape puts the memory cloud away, and leaving it does not bring it back.
	if vid != &"codescape":
		scene._memory_cloud.set_enabled(true)
	var ahead: Vector3 = -eye.global_transform.basis.z
	if _hands.is_empty():
		_hands = [FakeHand.new(0), FakeHand.new(1)]
	_hands[1].point_at("open", eye.global_position + ahead * 3.0, eye.transform)
	scene._parity.hull_source = 1
	if not scene._radial.visible:
		scene._open_top_labels_radial(scene.right_controller)
	scene._radial.scale = Vector3.ONE
	scene._radial.global_position = eye.global_position + ahead * 1.2
	scene._radial.look_at(eye.global_position, Vector3.UP)
	scene._radial.rotate_object_local(Vector3.UP, PI)
	scene._radial.scale = Vector3.ONE * 1.2 * scene.MENU_SCALE


func _in_use() -> Dictionary:
	return {"menu": scene._radial.visible, "left hand": scene._hands.hand_shown(0), "right hand": scene._hands.hand_shown(1),
		"ray": scene._hands.ray_shown(1), "selected name": not scene.hud.selection_line().is_empty(),
		"ontology phrase": scene._selection_label.visible == (scene._sel_volume == &"ontology"),
		"selection marks": scene._highlight_marks.multimesh.visible_instance_count > 1,
		"hulls": _hulls_as_there_is_room(), "palm hint": _seen.has("palm hint"),
		"hover ring": _seen.has("hover ring"), "line in the view": _seen.has("line in the view")}


# What goes away by itself, kept as somebody keeps it: an open palm, never held long enough
# to bring the panel, a node pointed at, and a line in the view.
func _keep_in_use() -> void:
	if int(opts["in_use"]) == 0 or _hands.is_empty():
		return
	# Fingers curled for one step start the wait again.
	_hands[0].palm_to_face("point" if scene._hands._gestures.palm_charge(0) > 0.5 else "open", eye.transform)
	scene.node_targeted_in_scene.emit(2)
	scene._say_in_view("Point and pinch to select\nHold an open palm to your face for the panel")


func _look_at_in_use() -> void:
	var hint: Label3D = scene._hands._palm_hint
	for one: Array in [["palm hint", hint], ["line in the view", scene._hud_cue],
			["hover ring", scene.get_node("SpatialEnvironment/GraphFocusRing")]]:
		if one[1] != null and (one[1] as Node3D).is_visible_in_tree():
			_seen[one[0]] = true


# All the hulls there are, or as many as the budget has room for now.
func _hulls_as_there_is_room() -> bool:
	var parity: Node = scene._parity
	return parity._clusters > 0 and parity.hull_count == mini(parity._clusters, int(scene._budget.caps["max_hulls"]))


# Whether the engine holds for every body what crowd_view.gd set, which only a renderer can say:
# it sets those that change and no others.
func _bodies_as_told() -> bool:
	for part: CrowdView.Part in scene._crowd._parts.values():
		var mesh: MultiMesh = part.view.multimesh
		if part.count > 0 and mesh.visible_instance_count != part.count:
			return false
		for i: int in part.count:
			var off: Color = mesh.get_instance_color(i) - part.inks[i]
			if not mesh.get_instance_transform(i).is_equal_approx(part.ats[i]) \
					or maxf(maxf(absf(off.r), absf(off.g)), maxf(absf(off.b), absf(off.a))) > 0.005:
				return false
			if mesh.use_custom_data and absf(mesh.get_instance_custom_data(i).r - part.marks[i].r) > 0.01:
				return false
	return true


func _desks_marked() -> bool:
	return int(opts["desks"]) == 0 or scene._room_marks._names.any(func(l: Label3D) -> bool: return l.visible)


func _step(frames: int, steps: int = 1) -> void:
	for i: int in frames:
		for conn: Node in scene._conns.values():
			conn._connected = true
		for k: int in steps:
			if _frame % 90 == 0:
				_feed_agents()
			_frame += 1
			_keep_in_use()
			var t0 := Time.get_ticks_usec()
			scene._physics_process(DT)
			_tick_ms.append((Time.get_ticks_usec() - t0) / 1000.0)
		_keep_all_at_once()
		for l: Node3D in scene._offline_labels.values():
			l.visible = false
		if scene._voice.card == null or not scene._voice.card.visible:
			scene._voice._say("Heard: \"Go to violet gate.\"", "Going to Violet Gate, in Knowledge.", Color(0.55, 0.80, 1.0), 0.0)
		scene.hud.get_node("HudRenderOnDemand").request_render()
		await process_frame
		_look_at_in_use()


func _measure(view: String) -> Dictionary:
	var calls: int = 0
	var tris: int = 0
	_seen.clear()
	for i: int in MEASURE_FRAMES:
		await _step(1)
		calls = maxi(calls, _info(RenderingServer.RENDERING_INFO_TOTAL_DRAW_CALLS_IN_FRAME))
		tris = maxi(tris, _info(RenderingServer.RENDERING_INFO_TOTAL_PRIMITIVES_IN_FRAME))
	var labels: int = scene._label_pool.filter(func(a: Node3D) -> bool: return a.visible).size()
	var drawn := {}
	var filled: bool = true
	for vid: StringName in scene._sources:
		drawn[vid] = scene._sources[vid].demand()
		filled = filled and int(drawn[vid]["nodes"]) > 0 and int(drawn[vid]["edges"]) > 0
	var missing: Array = []
	await RenderingServer.frame_post_draw
	var here := {"graphs": filled, "people": scene._avatars.size() == _people, "agents": scene._agents.size() == _working + _talking,
		"voice card": scene._voice.card.visible, "desk marks": _desks_marked(),
		"bodies as told": _bodies_as_told(),
		"memory cloud": scene._focused_volume == &"codescape" or (scene._memory_cloud.visible \
			and int(scene._memory_cloud.frame_demand()["cloud_rows"]) > 0)}
	if int(opts["in_use"]) != 0:
		here.merge(_in_use())
	if _aim != null:
		here.merge(_all_at_once())
	if _finished > 0:
		# What is behind the wearer is not drawn, so these are asked for where they are in view.
		var dots: Array = Array(scene._crowd._parts["Glows"].marks).slice(0, scene._crowd.count("Glows"))
		here["somebody speaking"] = view.ends_with("ontology") or dots.any(func(mark: Color) -> bool: return mark.r > 1.5)
		here["faded agents"] = view.ends_with("ontology") or scene._crowd._parts["FramesFaded"].count > 0
	for part: String in here:
		if not here[part]:
			missing.append(part)
	return {
		"draw_calls": calls, "triangles": tris, "labels": labels, "volumes": drawn,
		"avatars": scene._avatars.size(), "agents": scene._agents.size(),
		"memory_rows": int(scene._memory_cloud.frame_demand()["cloud_rows"]),
		"complete": missing.is_empty(), "missing": missing,
		"caps": {"gems": int(scene._budget.caps["gem_nodes"]), "cylinders": int(scene._budget.caps["cylinder_edges"]),
			"hulls": scene._parity.hull_count, "over_budget": bool(scene._budget.caps["over_budget"]),
			# What the allocator has left of its 95,000 triangles and 48 calls after what must be drawn.
			"spare_triangles": 95_000 - int(scene._budget.caps["tris_minimum"]),
			"spare_calls": 48 - int(scene._budget.caps["draw_calls"])},
	}


func _info(what: RenderingServer.RenderingInfo) -> int:
	return int(RenderingServer.get_rendering_info(what))


# What each part costs in the panel view: the frame with it less the frame without it.
func _parts() -> Dictionary:
	_stand("panel")
	await _step(1)
	_use("panel")
	await _step(SETTLE_FRAMES, SETTLE_STEPS)
	var parts := {
		"people_and_agents": [scene._crowd],
		"agent_effects": [scene.get_node("AgentEffectsRoot"), scene.agent_multi],
		"text": [scene.get("_text_batch")], "voice_card": [scene._voice.card],
		"panel": [scene.hud], "memory_cloud": [scene._memory_cloud],
		"surroundings": [scene.get_node("SpatialEnvironment")],
		"hands_and_rays": [scene._hands], "menu": [scene._radial],
		"selection": [scene._highlight_marks, scene._selection_label], "desk_marks": [scene._room_marks],
	}
	for vid: StringName in scene._volumes:
		parts[String(vid)] = [scene._volumes[vid]]
	var all: Vector2i = await _still()
	var out := {"all": [all.x, all.y]}
	for part: String in parts:
		var hidden: Array = parts[part].filter(func(n: Node3D) -> bool: return n != null and n.visible)
		for n: Node3D in hidden:
			n.visible = false
		var rest: Vector2i = await _still()
		for n: Node3D in hidden:
			n.visible = true
		out[part] = [all.x - rest.x, all.y - rest.y]
	return out


# The counters with nothing moving. The least of a few frames: the panel redraws itself in some.
func _still() -> Vector2i:
	var least := Vector2i.MAX
	for i: int in 6:
		await process_frame
		if i >= 2:
			least = least.min(Vector2i(_info(RenderingServer.RENDERING_INFO_TOTAL_DRAW_CALLS_IN_FRAME),
				_info(RenderingServer.RENDERING_INFO_TOTAL_PRIMITIVES_IN_FRAME)))
	return least


func _fill_graphs() -> void:
	var rng := RandomNumberGenerator.new()
	rng.seed = 7
	var vc: Array = [[int(opts["knowledge"]), KNOWLEDGE_FLAG, "page", 14], [int(opts["ontology"]), ONTOLOGY_FLAG, "owl_class", 28]]
	_fill(scene._vc_conn.client, vc, rng)
	_fill(scene._cs_conn.client, [[int(opts["codescape"]), 0, "file", 20]], rng)


# Clustered nodes with a hub to each cluster, and two edges a node, as graphs come.
func _fill(client: RefCounted, populations: Array, rng: RandomNumberGenerator) -> void:
	var nodes: Array = []
	var edges: Array = []
	var frame := StreamPeerBuffer.new()
	frame.put_u8(3)
	var id: int = 0
	for pop: Array in populations:
		var first: int = id + 1
		var centres: Array[Vector3] = []
		for k: int in int(pop[3]):
			centres.append(Vector3(rng.randfn(), rng.randfn(), rng.randfn()).normalized() * rng.randf_range(80.0, 320.0))
		for i: int in int(pop[0]):
			id += 1
			var hub: bool = i < centres.size()
			var k: int = i if hub else int(pow(rng.randf(), 1.6) * centres.size())
			var p: Vector3 = centres[k] + (Vector3.ZERO if hub else Vector3(rng.randfn(), rng.randfn(), rng.randfn()) * 32.0)
			nodes.append({"id": id, "label": "%s %d" % [TITLES[id % TITLES.size()], id], "node_type": pop[2],
				"metadata": {"type": pop[2], "quality_score": "0.8"}})
			frame.put_u32(id | int(pop[1]))
			for v: float in [p.x, p.y, p.z, 0.0, 0.0, 0.0, 0.0]:
				frame.put_float(v)
			frame.put_32(-1)
			frame.put_u32(k + 1)
			frame.put_float(0.0)
			frame.put_u32(k + 1)
			frame.put_float(1.0 if hub else rng.randf() * 0.2)
			if not hub:
				edges.append({"id": "e%d" % id, "source_id": id, "target_id": first + k, "weight": 1.0, "edge_type": "hierarchical"})
				edges.append({"id": "f%d" % id, "source_id": id, "target_id": rng.randi_range(first, id - 1), "weight": 0.4, "edge_type": "explicit_link"})
	client.ingest_text(JSON.stringify({"type": "initialGraphLoad", "nodes": nodes, "edges": edges}))
	client.ingest(frame.data_array)


func _fill_memory() -> void:
	var rows: int = int(opts["memory_rows"])
	var cloud: Node3D = scene._memory_cloud
	cloud.ingest_snapshot(Benchmark.synthetic_snapshot("shipping", rows).to_utf8_buffer())
	cloud.set_enabled(true)
	if int(opts["route"]) != 0:
		cloud.apply_query_response(Benchmark.synthetic_query_response("shipping", rows, 12))


# People at conversational distance with both hands up, either side of the middle volume.
func _fill_people() -> void:
	for i: int in range(scene._avatars.size(), _people):
		var id: String = "peer-%d" % i
		scene._on_avatar_joined("did:nostr:%064x" % (i + 1), "Person %d" % (i + 1), id)
		var side: float = -1.0 if i % 2 == 0 else 1.0
		var head := Vector3((0.45 + 0.4 * float(i / 2)) * side, 1.6, -1.1)
		scene._on_avatar_pose_updated(id, head, Quaternion(Vector3.UP, PI), true, true,
			head + Vector3(-0.2, -0.35, 0.2), Quaternion.IDENTITY, head + Vector3(0.2, -0.35, 0.2), Quaternion.IDENTITY)
	for i: int in _people:
		scene._avatars["peer-%d" % i].set_speaking(_finished > 0 and i == 0)


# One 0x23 frame naming every agent at work on a node, as the server's keep-alives do.
func _feed_agents() -> void:
	var n: int = _working
	var frame := StreamPeerBuffer.new()
	frame.put_u8(0x23)
	frame.put_u16(n)
	for i: int in n:
		var name: String = "%s %d" % [["coder", "reviewer", "tester", "researcher"][i % 4], i + 1]
		var payload := JSON.stringify({"state": "done" if i < _finished else "working", "name": name, "intent": "Reading the graph"}).to_utf8_buffer()
		frame.put_u16(15 + payload.size())
		frame.put_u32(AGENT_FLAG | (900_000 + i))
		frame.put_u32(1 + i * 7)
		frame.put_u8(1)
		frame.put_u32(1_000 + Time.get_ticks_msec())
		frame.put_u16(0)
		frame.put_data(payload)
	scene._vc_conn.client.ingest(frame.data_array)
