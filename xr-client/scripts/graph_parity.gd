extends Node
const PhysicsFields := preload("res://scripts/physics_fields.gd")
const BackendCaps := preload("res://scripts/backend_caps.gd")

## XR ↔ desktop parity wiring (WP1 domain colour, WP2 settings/filter sync,
## WP4 cluster hulls). GraphScene owns one of these and forwards three hooks
## to it: HUD intents (`handle_control`), routed text frames (`route_text`) and
## nothing else — the per-frame work runs in this node's own `_process`. All
## decision logic lives in Rust (`domain_palette.rs`, `settings_sync.rs`,
## `hulls.rs`, fronted by BinaryProtocolClient); this script only moves data
## between the client, the scene's tracked HUD state and the hull mesh.
##
## Receipt never writes: a peer's change is applied locally and is never
## echoed back to the server (ADR-2047; NIP-98 writes stay on the existing
## HUD-press path, XR-client.md Invariant 6).

const HULL_SHADER := preload("res://materials/cluster_hull.gdshader")
## ≤ 2 Hz rebuild poll; Rust skips the build when the drawn positions have not
## moved by a server unit (signature check), so a settled graph costs a hash.
const HULL_REBUILD_SEC: float = 0.5
const HULL_PADDING: float = 0.15        # desktop clusterHulls.padding
const HULL_MAX: int = 32                # desktop maxHulls; Rust ceiling is also 32
## How long the budget must have had no room before the wearer is told: it answers a new wish
## within half a second, and lets go of a peak after two.
const NO_ROOM_SEC: float = 3.0
const SOME_ROOM := "Only %d of %d hulls fit with so much in view. The rest come back by themselves."
## hulls.rs MAX_TRIS_PER_HULL: what a hull is taken for until some have been drawn.
const HULL_TRIS_MOST: float = 124.0
## Hulls that were cut come back when there has been room for them, and this much more, for as long
## as the visual extras wait (eye_candy.gd). Cut again soon after, they wait twice as long the next time.
const MORE_ROOM: float = 1.1
const MORE_AFTER_SEC: float = 8.0
const MORE_AFTER_MOST_SEC: float = 64.0
const SOON_SEC: float = 60.0
const NO_ROOM := "No room for hulls with so many people and things here. They come back by themselves."
const HULL_OPACITY: float = 0.08        # desktop clusterHulls.opacity
const PHYSICS_PATH := "/api/settings/physics"
const HANDLED_TYPES: Array[String] = ["settingsUpdated", "filter_update_success", "graphUpdated"]
## Rust PhysicsView field → GraphScene tracked var. dag_bias_k is mapped to the
## Hierarchy toggle separately (any positive bias = on, as the HUD writes 0.6).
const PHYSICS_FIELDS: Dictionary = {
	"repel_k": "_repel_k",
	"rest_length": "_rest_length",
	"scaling_ratio": "_scaling_ratio",
	"global_speed": "_global_speed",
	"damping": "_damping",
	"temperature": "_temperature",
	"dag_level_distance": "_dag_level_distance",
	"plane_bias_k": "_plane_bias_k",
	"plane_spacing": "_plane_spacing",
	"axis_compression_z": "_z_compression",
}

var hull_source: int = 0            # 0 off, 1 clusters, 2 communities
## The most hulls to draw now. It follows the FrameBudget pass (`offer_hulls`): down at once, up after
## a pause. HULL_MAX without one.
var max_hulls: int = HULL_MAX
var hull_count: int = 0
var hull_triangles: int = 0
var _clusters: int = -1             # hulls there would be with room for all; -1 = not known yet
var _tris_each: float = HULL_TRIS_MOST
var _all_drawn_once: bool = false   # `_tris_each` is of all of them and not of the largest few
var _budgeted: bool = false         # there is a budget pass
var _offered: int = -1              # its last answer since hulls were switched on; -1 = none yet
var _asked_blind: bool = true       # that answer was given before `_clusters` was known
var _more_sec: float = 0.0          # how long it has offered more than is drawn
var _more_least: int = 0            # and the least in that time
var _more_after: float = MORE_AFTER_SEC
var _since_more: float = INF
var _no_room_sec: float = 0.0
var _no_room_said: bool = false     # since hulls were switched on
var last_event: Dictionary = {}     # last handle_settings_text result (debug/tests)
var physics_refetches: int = 0      # GETs dispatched (debug/tests)

var _scene: Node = null
var _client: RefCounted = null
var _hud: Node = null
var _hull_inst: MeshInstance3D = null
var _hull_accum: float = 0.0
var _physics_get: HTTPRequest = null
# True at boot: read the server's physics once so the HUD starts from real values
# instead of the scene's seeds. Peers' later changes set it again (see settings events).
var _physics_wanted: bool = true
var _physics_inflight: bool = false
# The shared room size (ADR-2271), read as physics is: at boot, on another server, on a change.
const RoomSize := preload("res://scripts/room_size.gd")
const VISUAL_PATH := "/api/settings/visual"
var _visual_get: HTTPRequest = null
var _visual_wanted: bool = true
var _visual_inflight: bool = false
var _visual_retry_in: float = 0.0
var _visual_read: bool = false   # from the server in use
# Seconds until a failed read is retried (0 = not waiting). A failed boot read must not
# leave the HUD on seeds forever, and must not hammer a down server every frame.
var _physics_retry_in: float = 0.0
const PHYSICS_RETRY_SEC: float = 5.0

# Server physics state (GET /api/graph/settlement): the GPU actor's own settlement
# telemetry, polled every few seconds. One request in flight; failures show as
# "unavailable" instead of leaving a stale value on the HUD.
const SemanticFields := preload("res://scripts/semantic_fields.gd")
const SETTLE_PATH := "/api/graph/settlement"
const DEMO_PATH := "/api/agents/demo"
const DEMO_POLL_SEC: float = 4.0
# The six reserved agent ids of the shared demo (agent flag | 0xD001..0xD006).
const DEMO_AGENT_IDS: Array = [0x8000D001, 0x8000D002, 0x8000D003, 0x8000D004, 0x8000D005, 0x8000D006]
const SETTLE_POLL_SEC: float = 3.0
var _settle_get: HTTPRequest = null
var _settle_inflight: bool = false
var _settle_timer: float = 0.0

# Shared agents demo (ADR-2142): the server runs it; this only mirrors its state and controls it.
var _demo_get: HTTPRequest = null
var _demo_inflight: bool = false
var _demo_timer: float = 0.0
var _demo_running: bool = false

# GET /api/bots/data, for its `sourceSilent` alone and only while the agents are listed: the frames
# go on naming the agents of a source that has stopped answering.
const ROSTER_PATH := "/api/bots/data"
const ROSTER_POLL_SEC: float = 10.0     # the desktop's, when nothing happens
var _roster_get: HTTPRequest = null
var _roster_inflight: bool = false
var _roster_timer: float = 0.0

# Forces tab (the physics `semantic` group). Everything is driven by the shared document
# (data/semantic_fields.json); values shown are only ones READ from the server or just written
# through the physics PUT, never a default presented as live.
var _fields: RefCounted = null
var _forces_values: Dictionary = {}
var _forces_group: int = 0


## Wire to the scene. `graph_root` is the fitted server-space root the node
## MultiMeshes live under; the hull mesh goes there so it shares their space.
func setup(scene: Node, client: RefCounted, graph_root: Node3D, hud: Node) -> void:
	_scene = scene
	_client = client
	_hud = hud
	if graph_root != null:
		_hull_inst = MeshInstance3D.new()
		_hull_inst.name = "ClusterHulls"
		_hull_inst.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		var mat := ShaderMaterial.new()
		mat.shader = HULL_SHADER
		mat.set_shader_parameter("opacity", HULL_OPACITY)
		_hull_inst.material_override = mat
		_hull_inst.visible = false
		graph_root.add_child(_hull_inst)
	_physics_get = HTTPRequest.new()
	_physics_get.timeout = 8.0
	add_child(_physics_get)
	_physics_get.request_completed.connect(_on_physics_get_completed)
	_visual_get = HTTPRequest.new()
	_visual_get.timeout = 8.0
	add_child(_visual_get)
	_visual_get.request_completed.connect(_on_visual_get_completed)
	_settle_get = HTTPRequest.new()
	_settle_get.timeout = 4.0
	add_child(_settle_get)
	_settle_get.request_completed.connect(_on_settle_completed)
	_demo_get = HTTPRequest.new()
	_demo_get.timeout = 4.0
	add_child(_demo_get)
	_demo_get.request_completed.connect(_on_demo_get_completed)
	_roster_get = HTTPRequest.new()
	_roster_get.timeout = 4.0
	add_child(_roster_get)
	_roster_get.request_completed.connect(_on_roster_get_completed)
	_refresh_hud()


## HUD intents this helper owns. Returns true when the action was consumed.
func handle_control(action: String) -> bool:
	match action:
		"color_mode_toggle":
			# Cycle domain -> community -> codescape; the backend's default palette is
			# re-applied by GraphScene on every backend switch.
			if _client != null and _client.has_method("set_color_mode"):
				_client.set_color_mode((int(_client.get_color_mode()) + 1) % 3)
			_refresh_hud()
			return true
		"agent_offsets_toggle":
			if _client != null and _client.has_method("set_agent_offsets"):
				_client.set_agent_offsets(not bool(_client.get_agent_offsets()))
				if _hud != null and _hud.has_method("set_agent_offsets_state"):
					_hud.set_agent_offsets_state(bool(_client.get_agent_offsets()))
			return true
		"toggle_demo":
			# Ask the server for the OPPOSITE of what it is doing. The state shown follows the
			# server's answer, never the click, so both clients always agree.
			if _scene != null and _scene.has_method("_post_demo"):
				_scene._post_demo(not _demo_running)
			return true
		"forces_prev":
			_forces_group = posmod(_forces_group - 1, _fields_ref().groups.size())
			_render_forces()
			return true
		"forces_next":
			_forces_group = posmod(_forces_group + 1, _fields_ref().groups.size())
			_render_forces()
			return true
		"forces_toggle":
			var t: Dictionary = _fields_ref().toggle_for(_current_group())
			if _forces_values.has(t["path"]):   # nothing read yet => no state to flip
				_forces_write(t, not bool(_forces_values[t["path"]]))
			return true
		"hulls_cycle":
			hull_source = (hull_source + 1) % 3
			_hull_accum = HULL_REBUILD_SEC   # rebuild on the next frame
			if hull_source == 0:
				_clear_hulls()
				_no_room_said = false
			_ask_anew()
			_refresh_hud()
			return true
	if action.begins_with("forces_step:"):
		var parts: PackedStringArray = action.split(":")
		if parts.size() == 3:
			_forces_step(int(parts[1]), int(parts[2]))
			return true
	return false


## Route one text frame of a type this helper handles. Returns false (frame not
## consumed) for every other type so GraphScene's own match keeps routing.
func route_text(json: String, msg_type: String) -> bool:
	if not HANDLED_TYPES.has(msg_type):
		return false
	if _client == null or not _client.has_method("handle_settings_text"):
		return true
	last_event = _client.handle_settings_text(json)
	match str(last_event.get("kind", "")):
		"node_filter":
			# Rust already applied the filter to the render store; the next pack greys
			# the excluded nodes and their edges (ADR-2188 D4: greyed, not removed).
			_set_scene("_selection_dirty", true)
			_notice("Node filter changed in another session — view updated")
		"refetch":
			if str(last_event.get("category", "")) == "physics":
				_physics_wanted = true
			elif str(last_event.get("category", "")) == "visual":
				_visual_wanted = true
		"filter_ack", "graph_updated", "ignored":
			pass
	return true


func _process(delta: float) -> void:
	if _client != null and _client.has_method("poll_graph_refetch"):
		_client.poll_graph_refetch()
	if _physics_retry_in > 0.0:
		_physics_retry_in -= delta
		if _physics_retry_in <= 0.0:
			_physics_wanted = true
	_visual_retry_in = maxf(_visual_retry_in - delta, 0.0)
	if _server_is_there():
		_maybe_fetch_physics()
		_maybe_fetch_visual()
		_poll_settlement(delta)
		_poll_demo(delta)
		_poll_roster(delta)
	else:
		if _get_scene("_physics_state_text", "") != "":
			apply_settlement_body("")
		_forget_roster()
	_say_no_room(delta)
	if hull_source == 0 or _client == null or not _client.has_method("build_hull_mesh"):
		return
	_follow_budget(delta)
	if _budgeted and _offered < 0:
		return                          # drawing all of them first would make them flash
	_hull_accum += delta
	if _hull_accum < HULL_REBUILD_SEC:
		return
	_hull_accum = 0.0
	var d: Dictionary = _client.build_hull_mesh(hull_source, HULL_PADDING, max_hulls, _clusters >= 0)
	if bool(d.get("changed", false)):
		_apply_hull_dict(d)


## Build the one-surface hull ArrayMesh from a Rust hull dictionary. Returns
## null for an empty dictionary. Shared with perf/benchmark.gd.
static func make_hull_mesh(d: Dictionary) -> ArrayMesh:
	var verts: PackedVector3Array = d.get("vertices", PackedVector3Array())
	if verts.is_empty():
		return null
	var arrays: Array = []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = verts
	arrays[Mesh.ARRAY_NORMAL] = d.get("normals", PackedVector3Array())
	arrays[Mesh.ARRAY_COLOR] = d.get("colors", PackedColorArray())
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh


func _apply_hull_dict(d: Dictionary) -> void:
	var prev: int = hull_count
	hull_count = int(d.get("hulls", 0))
	hull_triangles = int(d.get("triangles", 0))
	_clusters = int(d.get("clusters", hull_count))
	if hull_count > 0:
		var all: bool = max_hulls >= _clusters
		if all or not _all_drawn_once:
			_tris_each = float(hull_triangles) / hull_count
		_all_drawn_once = _all_drawn_once or all
	if _hull_inst != null:
		_hull_inst.mesh = make_hull_mesh(d)
		_hull_inst.visible = _hull_inst.mesh != null
	if prev != hull_count:
		_refresh_hud()


## Hulls and triangles to ask the budget for. While some are left out this is still what all of them
## would take: asking for those on show would be answered with those, for good.
func hull_demand() -> Vector2i:
	if hull_source == 0:
		return Vector2i.ZERO
	if _clusters < 0:
		return Vector2i(HULL_MAX, int(HULL_MAX * HULL_TRIS_MOST))
	if max_hulls >= _clusters:
		return Vector2i(HULL_MAX, hull_triangles)
	return Vector2i(HULL_MAX, ceili(_clusters * _tris_each * MORE_ROOM))


## The budget's answer to `hull_demand`, a few times a second.
func offer_hulls(most: int) -> void:
	_budgeted = true
	if hull_source == 0:
		return
	_offered = most
	if _asked_blind:
		max_hulls = most
		_asked_blind = _clusters < 0


# Fewer at once, so that the frame is never over. More only after a pause.
func _follow_budget(delta: float) -> void:
	_since_more += delta
	if _offered < 0 or _offered == max_hulls:
		_more_sec = 0.0
	elif _offered < max_hulls:
		if _offered < _clusters:
			_more_after = minf(_more_after * 2.0, MORE_AFTER_MOST_SEC) if _since_more < SOON_SEC else MORE_AFTER_SEC
			_since_more = INF
		max_hulls = _offered
		_more_sec = 0.0
	else:
		_more_least = _offered if _more_sec == 0.0 else mini(_more_least, _offered)
		_more_sec += delta
		if _more_sec >= _more_after:
			max_hulls = _more_least
			_more_sec = 0.0
			_since_more = 0.0


# Somebody has just switched hulls on or to another kind: nothing known of the last ones holds.
func _ask_anew() -> void:
	max_hulls = HULL_MAX
	_clusters = -1
	_tris_each = HULL_TRIS_MOST
	_all_drawn_once = false
	_offered = -1
	_asked_blind = true
	_more_sec = 0.0
	_more_after = MORE_AFTER_SEC
	_since_more = INF


# Tells the wearer once why hulls that are switched on do not all show: on the panel, where the switch
# is, so it waits until the panel is open.
func _say_no_room(delta: float) -> void:
	_no_room_sec = _no_room_sec + delta if hull_source != 0 and max_hulls < _clusters else 0.0
	if _no_room_sec < NO_ROOM_SEC or _no_room_said or _hud == null or not _hud.is_visible_in_tree():
		return
	_no_room_said = true
	_hud.flash_notice(NO_ROOM if hull_count == 0 else SOME_ROOM % [hull_count, _clusters])


func _clear_hulls() -> void:
	hull_count = 0
	hull_triangles = 0
	if _hull_inst != null:
		_hull_inst.mesh = null
		_hull_inst.visible = false


# --- physics read-back (the fix for the one-way write) ----------------------

# A peer changed physics: re-read it (the server sends no values on the wire).
# Deferred while one of our own writes is in flight, so the read can never race
# the staged commit in GraphScene._on_physics_completed.
func _maybe_fetch_physics() -> void:
	if not _physics_wanted or _physics_inflight or _physics_get == null or _scene == null:
		return
	if bool(_get_scene("_physics_pending", false)):
		return
	if not _scene.has_method("_http_base") or not _scene.has_method("_auth_headers"):
		_physics_wanted = false
		return
	var url: String = "%s%s" % [_scene._http_base(), PHYSICS_PATH]
	var headers: PackedStringArray = _scene._auth_headers(url, "GET", "")
	if _physics_get.request(url, headers, HTTPClient.METHOD_GET) != OK:
		return   # retry next frame
	_physics_wanted = false
	_physics_inflight = true
	physics_refetches += 1


func _on_physics_get_completed(result: int, code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	_physics_inflight = false
	if result != HTTPRequest.RESULT_SUCCESS or code < 200 or code >= 300:
		push_warning("GraphParity: physics re-read failed (result=%d code=%d); retrying in %ds" % [result, code, int(PHYSICS_RETRY_SEC)])
		_physics_retry_in = PHYSICS_RETRY_SEC
		return
	apply_physics_body(body.get_string_from_utf8())


func _maybe_fetch_visual() -> void:
	if not _visual_wanted or _visual_inflight or _visual_retry_in > 0.0 or _visual_get == null \
			or _scene == null or not _scene.has_method("set_server_room_width"):
		return
	var url: String = "%s%s" % [_scene._http_base(), VISUAL_PATH]
	if _visual_get.request(url, _scene._auth_headers(url, "GET", ""), HTTPClient.METHOD_GET) == OK:
		_visual_wanted = false
		_visual_inflight = true


# A server that fails after it was read leaves the room as it is. One that was never read gives the
# setting's default: what holds until then is another server's.
func _on_visual_get_completed(result: int, code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	_visual_inflight = false
	var doc := JSON.new()
	if result != HTTPRequest.RESULT_SUCCESS or code != 200 or doc.parse(body.get_string_from_utf8()) != OK:
		_visual_wanted = true
		_visual_retry_in = PHYSICS_RETRY_SEC
		if not _visual_read:
			_scene.set_server_room_width(0.0)
		return
	_visual_read = true
	_scene.set_server_room_width(RoomSize.in_visual(doc.data))


## Apply a GET /api/settings/physics body to the scene's tracked HUD state.
## Public so tests can drive it without a server.
func apply_physics_body(text: String) -> Dictionary:
	if _client == null or not _client.has_method("parse_physics_view"):
		return {}
	var view: Dictionary = _client.parse_physics_view(text)
	for k: String in PHYSICS_FIELDS:
		if view.has(k):
			_set_scene(PHYSICS_FIELDS[k], float(view[k]))
	if view.has("dag_bias_k"):
		_set_scene("_dag_bias_on", float(view["dag_bias_k"]) > 0.0)
	if view.has("rest_when_settled"):
		_set_scene("_rest_when_settled", float(view["rest_when_settled"]) > 0.0)
	_read_forces(text)
	if view.has("lin_log_mode"):
		_set_scene("_lin_log", float(view["lin_log_mode"]) > 0.0)
	if view.has("adaptive_speed"):
		_set_scene("_adaptive_speed", float(view["adaptive_speed"]) > 0.0)
	if not view.is_empty() and _scene != null and _scene.has_method("_refresh_controls_status"):
		_scene._refresh_controls_status()
	return view


# --- Forces tab ---------------------------------------------------------------

func _fields_ref() -> RefCounted:
	if _fields == null:
		_fields = SemanticFields.load_default()
	return _fields


func _current_group() -> String:
	return String(_fields_ref().groups[_forces_group])


## Take the layout mode and the `semantic` group out of a GET /api/settings/physics body (flat or enveloped).
func _read_forces(text: String) -> void:
	var json := JSON.new()
	if json.parse(text) != OK or typeof(json.data) != TYPE_DICTIONARY:
		return
	var body: Dictionary = json.data
	if body.has("data") and typeof(body["data"]) == TYPE_DICTIONARY:
		body = body["data"]
	# The mode the server runs, so that the button does not start from the first one.
	if typeof(body.get("centerGravityK")) == TYPE_FLOAT:
		_set_scene("_center_gravity_k", body["centerGravityK"])
	var mode: int = PhysicsFields.layout_modes().find(str(body.get("layoutMode", "")))
	if mode >= 0:
		_set_scene("_layout_mode_idx", mode)
	var read: Dictionary = _fields_ref().read_view(body)
	if read.is_empty():
		return
	_forces_values.merge(read, true)
	_render_forces()


func _render_forces() -> void:
	if _hud == null or not _hud.has_method("render_forces"):
		return
	var f: RefCounted = _fields_ref()
	var group: String = _current_group()
	var rows: Array = []
	for r: Dictionary in f.sliders_for(group):
		var known: bool = _forces_values.has(r["path"])
		rows.append({
			"idle": f.idle_for(r, _forces_values),
			"label": String(r["label"]),
			"value": f.format_value(r, _forces_values[r["path"]]) if known else "…",
			"hint": String(r["description"]),
		})
	var t: Dictionary = f.toggle_for(group)
	var enabled: Variant = _forces_values.get(t["path"], null)
	_hud.render_forces(group, _forces_group, f.groups.size(), enabled, rows)


## One -/+ press on slider row `index` of the current force.
func _forces_step(index: int, direction: int) -> void:
	var sliders: Array = _fields_ref().sliders_for(_current_group())
	if index < 0 or index >= sliders.size():
		return
	var r: Dictionary = sliders[index]
	if not _forces_values.has(r["path"]):
		return   # nothing read from the server yet: there is no value to step from
	_forces_write(r, _fields_ref().stepped(r, float(_forces_values[r["path"]]), direction))


## Write ONE field through the physics PUT (the server deep-merges it). The page changes only
## if the request could actually start; a read-back then confirms or corrects it.
func _forces_write(row: Dictionary, value: Variant) -> void:
	if _scene == null or not _scene.has_method("_put_physics_body"):
		return
	if _scene.has_method("backend_supports") and not _scene.backend_supports(BackendCaps.PHYSICS_WRITE):
		return
	if _scene._put_physics_body(_fields_ref().patch_for(String(row["path"]), value)):
		_forces_values[row["path"]] = value
		_render_forces()


# --- shared agents demo --------------------------------------------------------

## The server's demo state from a GET/POST /api/agents/demo body: 1 running, 0 stopped, -1 when the
## body is not a demo status (unreachable, malformed, not a boolean). Static so tests need no server.
static func parse_demo_status(text: String) -> int:
	var json := JSON.new()
	if json.parse(text) != OK or typeof(json.data) != TYPE_DICTIONARY:
		return -1
	var body: Dictionary = json.data
	if body.has("data") and typeof(body["data"]) == TYPE_DICTIONARY:
		body = body["data"]
	var running: Variant = body.get("running")
	if typeof(running) != TYPE_BOOL:
		return -1
	return 1 if running else 0


func demo_running() -> bool:
	return _demo_running


## Adopt the server's demo state. When the demo has just STOPPED (from either client) its six
## agents leave the registry at once instead of fading over the evidence TTL; real agents are
## untouched because only the reserved ids are retired.
func apply_demo_body(text: String) -> void:
	var st: int = parse_demo_status(text)
	if st < 0:
		return
	var running: bool = st == 1
	var stopped_now: bool = _demo_running and not running
	_demo_running = running
	if stopped_now and _client != null and _client.has_method("retire_agents"):
		var ids := PackedInt32Array()
		for id: int in DEMO_AGENT_IDS:
			ids.append(id)
		_client.retire_agents(ids)
		if _scene != null and _scene.has_method("_reconcile_embodiment"):
			_scene._reconcile_embodiment()
	if _hud != null and _hud.has_method("set_demo_active"):
		_hud.set_demo_active(running)


func _poll_demo(delta: float) -> void:
	if _demo_get == null or _demo_inflight or _scene == null:
		return
	if _scene.has_method("backend_supports") and not _scene.backend_supports(BackendCaps.DEMO):
		return
	_demo_timer -= delta
	if _demo_timer > 0.0:
		return
	if not _scene.has_method("_http_base") or not _scene.has_method("_auth_headers"):
		return
	var url: String = "%s%s" % [_scene._http_base(), DEMO_PATH]
	if _demo_get.request(url, _scene._auth_headers(url, "GET", ""), HTTPClient.METHOD_GET) != OK:
		_demo_timer = DEMO_POLL_SEC
		return
	_demo_inflight = true


func _on_demo_get_completed(result: int, code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	_demo_inflight = false
	_demo_timer = DEMO_POLL_SEC
	if result == HTTPRequest.RESULT_SUCCESS and code >= 200 and code < 300:
		apply_demo_body(body.get_string_from_utf8())


# --- a source of agents that fell silent ------------------------------------------------

## What to say beside the agents, in the desktop's words (`sourceSilence.ts`): "" while every source
## answers, and for a server that does not tell. `now` is in Unix seconds, `bias_min` the minutes
## that local time is ahead of UTC.
static func describe_silence(text: String, now: float, bias_min: int) -> String:
	var json := JSON.new()
	if json.parse(text) != OK or typeof(json.data) != TYPE_DICTIONARY:
		return ""
	var body: Dictionary = json.data
	if body.get("data") is Dictionary:
		body = body["data"]
	var silent: Variant = body.get("sourceSilent")
	if not silent is Dictionary:
		return ""
	var at: String = _clock(str(silent.get("lastAnswer", "")), now, bias_min)
	if is_same(silent.get("everySource"), true):
		return "Agents as of %s, source not answering" % at if at != "" else "Agent source not answering"
	return "One agent source not answering" + (" since %s" % at if at != "" else "")


# A time of today by the clock, an older one with its day. The server writes UTC, with a fraction of
# a second that Godot cannot read. "" for anything else.
static func _clock(utc: String, now: float, bias_min: int) -> String:
	var form := RegEx.create_from_string("^(\\d{4}-\\d\\d-\\d\\dT\\d\\d:\\d\\d:\\d\\d)(\\.\\d+)?(Z|\\+00:00)$")
	var m: RegExMatch = form.search(utc)
	if m == null:
		return ""
	var ahead: int = bias_min * 60
	var local: String = Time.get_datetime_string_from_unix_time(
			Time.get_unix_time_from_datetime_string(m.get_string(1)) + ahead, true)
	var today: String = Time.get_date_string_from_unix_time(int(now) + ahead)
	return local.substr(11, 5) if local.begins_with(today) else local.left(16)


## Apply a roster body to the Agents page. Public so tests can drive it.
func apply_roster_body(text: String) -> void:
	_show_silence(describe_silence(text, Time.get_unix_time_from_system(),
			int(Time.get_time_zone_from_system()["bias"])))


func _show_silence(line: String) -> void:
	if _hud != null and _hud.has_method("set_agents_notice"):
		_hud.set_agents_notice(line)


func _poll_roster(delta: float) -> void:
	_roster_timer -= delta
	if _roster_get == null or _roster_inflight or _roster_timer > 0.0 \
			or _hud == null or not _hud.has_method("lists_agents") or not _hud.lists_agents():
		return
	_roster_timer = ROSTER_POLL_SEC
	var url: String = "%s%s" % [_scene._http_base(), ROSTER_PATH]
	_roster_inflight = _roster_get.request(url, _scene._auth_headers(url, "GET", ""), HTTPClient.METHOD_GET) == OK


# A poll that failed says nothing of the sources: what was said stays, with its time.
func _on_roster_get_completed(result: int, code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	_roster_inflight = false
	if result == HTTPRequest.RESULT_SUCCESS and code >= 200 and code < 300:
		apply_roster_body(body.get_string_from_utf8())


# Without the server, and before another one has answered.
func _forget_roster() -> void:
	if _roster_inflight:
		_roster_get.cancel_request()
		_roster_inflight = false
	_roster_timer = 0.0
	_show_silence("")


# --- server physics state ----------------------------------------------------

## One-line, honest description of a /api/graph/settlement body. A fallback (the GPU did
## not answer) and an unreachable or malformed endpoint are their own states, never a
## guess dressed up as a measurement. Static so tests can drive it without a server.
static func describe_physics_state(text: String) -> String:
	# JSON.new().parse() reports failure as a code. parse_string() would log an engine
	# error on every bad or empty body, i.e. every poll while the server is unreachable.
	var json := JSON.new()
	if json.parse(text) != OK or typeof(json.data) != TYPE_DICTIONARY:
		return "unavailable"
	var body: Dictionary = json.data
	if body.has("data") and typeof(body["data"]) == TYPE_DICTIONARY:
		body = body["data"]
	var st: Variant = body.get("settlementState")
	if typeof(st) != TYPE_DICTIONARY:
		return "unavailable"
	if body.get("telemetryLive", false) != true:
		return "GPU not reporting"
	# Two reasons to stand still that are not a pause. An older server gives neither.
	if is_same(body.get("engineMissing"), true):
		return "no graphics engine, so the layout stands still"
	if is_same(body.get("engineFailed"), true):
		return "stopped, the graphics engine had errors; changing a force tries again"
	if body.get("physicsRunning", false) != true:
		# At rest by itself, not switched off. An older server does not say which.
		if is_same(body.get("switchedOff"), false) and (st as Dictionary).get("isSettled", false) == true:
			return "settled, at rest until something changes"
		return "paused"
	if (st as Dictionary).get("isSettled", false) == true:
		return "settled"
	return "settling KE %.2f" % float((st as Dictionary).get("kineticEnergy", 0.0))


## Apply a settlement body to the HUD status line. Public so tests can drive it.
func apply_settlement_body(text: String) -> String:
	var label: String = describe_physics_state(text)
	_set_scene("_physics_state_text", label)
	if _scene != null and _scene.has_method("_refresh_controls_status"):
		_scene._refresh_controls_status()
	return label


func _poll_settlement(delta: float) -> void:
	if _settle_get == null or _settle_inflight or _scene == null:
		return
	_settle_timer -= delta
	if _settle_timer > 0.0:
		return
	if not _scene.has_method("_http_base") or not _scene.has_method("_auth_headers"):
		return
	var url: String = "%s%s" % [_scene._http_base(), SETTLE_PATH]
	var headers: PackedStringArray = _scene._auth_headers(url, "GET", "")
	if _settle_get.request(url, headers, HTTPClient.METHOD_GET) != OK:
		_settle_timer = SETTLE_POLL_SEC
		return
	_settle_inflight = true


func _on_settle_completed(result: int, code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	_settle_inflight = false
	_settle_timer = SETTLE_POLL_SEC
	if result != HTTPRequest.RESULT_SUCCESS or code < 200 or code >= 300:
		apply_settlement_body("")
		return
	apply_settlement_body(body.get_string_from_utf8())


# --- helpers -----------------------------------------------------------------

# These readings are of the graph that is connected. Without it they would knock every second or
# so at a server that is gone, that refused this headset, or whose certificate nobody has
# confirmed, while the connection itself waits.
func _server_is_there() -> bool:
	var conn: Variant = _get_scene("_vc_conn", null)
	return conn == null or conn.is_connected_now()


## GraphScene switched backend: drop every poll addressed to the old server and
## read the new one's physics afresh (its GET exists on both backends).
func on_backend_switched() -> void:
	for req: HTTPRequest in [_physics_get, _visual_get, _settle_get, _demo_get]:
		if req != null:
			req.cancel_request()
	_physics_inflight = false
	_settle_inflight = false
	_demo_inflight = false
	_physics_wanted = true
	_physics_retry_in = 0.0
	_visual_inflight = false
	_visual_wanted = true
	_visual_retry_in = 0.0
	_visual_read = false


## Select the colour mode the active backend defaults to (Codescape: its own
## community palette, since code nodes carry no corpus domain; VisionClaw: the
## desktop domain palette) and reflect it on the HUD.
func apply_backend_palette(backend_mode: String) -> void:
	if _client == null or not _client.has_method("set_color_mode"):
		return
	var mode: int = 2 if backend_mode == "codescape" else 0
	if _client.has_method("default_color_mode_for_backend"):
		mode = int(_client.default_color_mode_for_backend(backend_mode))
	_client.set_color_mode(mode)
	_refresh_hud()


func _refresh_hud() -> void:
	if _hud == null or not _hud.has_method("set_visual_modes"):
		return
	var mode: int = int(_client.get_color_mode()) if _client != null and _client.has_method("get_color_mode") else 0
	_hud.set_visual_modes(mode, hull_source, hull_count)


func _notice(text: String) -> void:
	if _hud != null and _hud.has_method("flash_notice"):
		_hud.flash_notice(text, 4.0)


func _set_scene(prop: String, value: Variant) -> void:
	if _scene != null and prop in _scene:
		_scene.set(prop, value)


func _get_scene(prop: String, fallback: Variant) -> Variant:
	if _scene != null and prop in _scene:
		return _scene.get(prop)
	return fallback
