extends Node3D
const AvatarScript := preload("res://scripts/avatar.gd")
const StartSpot := preload("res://scripts/start_spot.gd")
const BackendCaps := preload("res://scripts/backend_caps.gd")
const PhysicsFields := preload("res://scripts/physics_fields.gd")
# XR phase 1 (ADR-2158/2159): one connection per content source, three volumes.
const BackendConnection := preload("res://scripts/backend_connection.gd")
const ConnectionVolumeSource := preload("res://scripts/connection_volume_source.gd")
const VolumeArrangementScript := preload("res://scripts/volume_arrangement.gd")
const SpatialVolume := preload("res://scripts/spatial_volume.gd")
const EmulatedVolumeScene := preload("res://scenes/EmulatedVolume.tscn")
const NativeContainerShim := preload("res://scripts/native_container_shim.gd")
const LinkLayerScript := preload("res://scripts/link_layer.gd")
const BridgeLinkSource := preload("res://scripts/bridge_link_source.gd")
const XrPrefs := preload("res://scripts/xr_prefs.gd")
const BuildStamp := preload("res://scripts/build_stamp.gd")
const SpacePortalsScript := preload("res://scripts/space_portals.gd")
const RoomSize := preload("res://scripts/room_size.gd")
const Refusal := preload("res://scripts/refusal.gd")
const SplatVolumeScript := preload("res://scripts/splat_volume.gd")
const VolumePicker := preload("res://scripts/volume_picker.gd")
const FramePicker := preload("res://scripts/frame_picker.gd")
const LinkPicker := preload("res://scripts/link_picker.gd")
const HandInput := preload("res://scripts/hand_input.gd")
const XRTheme := preload("res://scripts/xr_theme.gd")
const HeadsetConfig := preload("res://scripts/headset_config.gd")
const NetTrust := preload("res://scripts/net_trust.gd")
const CandidateMark := preload("res://scripts/candidate_mark.gd")
const ConnectionGuide := preload("res://scripts/connection_guide.gd")
const VoiceControl := preload("res://scripts/voice_control.gd")
const Passthrough := preload("res://scripts/passthrough.gd")
const StickTravel := preload("res://scripts/stick_travel.gd")
const TravelTunnel := preload("res://scripts/travel_tunnel.gd")

const AVATAR_TEMPLATE_PATH := "res://scenes/Avatar.tscn"
const AGENT_TEMPLATE_PATH := "res://scenes/AgentAvatar.tscn"

# Radius the selection arbiter uses for an agent core (mesh radius + a small
# acquisition margin). The Rust dwell resolver applies its own target-size floor.
const AGENT_SELECT_RADIUS: float = 0.2
# How close to an agent's centre a ray must pass for the agent to win a press over the
# node behind it. The wider select radius applies only where no node or link is hit, so
# an agent working at a node does not make its neighbours unpickable.
const AGENT_CORE_RADIUS: float = 0.05

# The dot(camera_forward, dir_to_agent) above which the user is deemed to be
# gazing at an agent — a ~25° head-gaze cone (cos 25° ≈ 0.906), feeding the
# agent's mutual-gaze model.
const MUTUAL_GAZE_DOT: float = 0.9

# HTTP origin for the intervention decide POST, derived from the ws:// backend
# base by scheme swap (ws→http, wss→https) unless XR_BACKEND_HTTP overrides.

# Reconnect with exponential backoff, unbounded: a headset that goes to sleep
# (SteamVR standby on the Vive today; a Quest in its case once the standalone
# build ships) must rejoin when it wakes, however long that takes.
const RECONNECT_BASE_DELAY_SEC: float = 2.0
const RECONNECT_MAX_DELAY_SEC: float = 60.0

# Presence close codes the user is told about (docs/reference/websocket-protocol.md).
const PRESENCE_NOT_ADMITTED: int = 4403
const PRESENCE_ROOM_FULL: int = 4409
const PRESENCE_REPLACED: int = 4410
const PRESENCE_NOTICE_SEC: float = 12.0

# XR fit-to-view: the server streams graph coordinates spanning hundreds of
# metres centred nowhere near the user. A flat client frames its camera to the
# graph AABB; XR cannot move the user's physical floor, so instead we scale and
# recentre the whole graph (GraphRoot) into a room-sized volume anchored in
# front of the standing user (the fit itself lives in spatial_volume.gd, ADR-2158).
const GRAPH_TARGET_SPAN: float = 2.4          # metres — longest AABB axis maps to this
const GRAPH_ANCHOR := Vector3(0.0, 1.3, -1.6) # in front of XROrigin, ~chest height

# GraphRoot's fit-scale shrinks node/edge geometry along with positions, so a
# raw 0.5 m node sphere becomes sub-pixel. Nodes and edges compensate by the
# inverse of the fit scale to hold a fixed apparent world size. Mesh radii come
# from GraphScene.tscn (SphereMesh r=0.5, CylinderMesh r=0.03).
const NODE_MESH_RADIUS: float = 0.5
const EDGE_MESH_RADIUS: float = 0.03
const EDGE_WORLD_RADIUS: float = 0.0015       # ~1.5 mm edge tube
const BEAM_MESH_RADIUS: float = 0.02          # agent_beam CylinderMesh authoring radius

# Grab hysteresis: engagement is decided Rust-side (XrInteraction
# ACTIVATION_THRESHOLD = 0.7); release happens here when the trigger falls
# below this lower bound, so a half-pulled trigger can't flicker drag
# start/end at the boundary.
const GRAB_RELEASE: float = 0.4

# Controller locomotion: trackpad/stick slides the XR rig through the graph
# volume in the head-facing horizontal plane.
const LOCOMOTION_DEADZONE: float = 0.15
# One turn of a bare hand's sideways pull (== hand_gesture.rs TURN_DEG).
const HAND_TURN_DEG: float = 30.0

# Backend endpoint resolution (env-overridable). The Rust hot-path crate owns the
# wire; GDScript only supplies URLs/credentials and pumps the inbox each frame.
const DEFAULT_BACKEND_WS := "ws://localhost:4000"
const GRAPH_STREAM_PATH := "/wss"
const PRESENCE_PATH := "/ws/presence"
# What each connection serves (BackendCaps, ADR-2143 A6) is held by the
# connection; every request helper asks _gate_for_volume() before dispatching.
#
# E3 bindings (phase-1 contract §1): volume → (connection, class mask, ring yaw).
const VOLUME_BINDINGS := {
	&"knowledge": {"conn": &"visionclaw", "mask": 0b0001, "yaw": -60.0, "name": "Knowledge"},
	&"ontology": {"conn": &"visionclaw", "mask": 0b0010, "yaw": 60.0, "name": "Ontology"},
	&"codescape": {"conn": &"codescape", "mask": 0b1000, "yaw": 0.0, "name": "Codescape"},
}
const VOLUME_ORDER: Array[StringName] = [&"knowledge", &"ontology", &"codescape"]
# The VisionClaw overlays (agents, beams, hulls, labels, ray picking, drag, query
# planes) live under GraphRoot, which follows this volume's Content transform.
const OVERLAY_VOLUME := &"knowledge"
var _conns: Dictionary = {}            # conn_id → BackendConnection
var _vc_conn: Node = null
var _cs_conn: Node = null
var _arrangement: Node3D = null
var _volumes: Dictionary = {}          # volume_id → EmulatedVolume
var _sources: Dictionary = {}          # volume_id → ConnectionVolumeSource
var _offline_labels: Dictionary = {}   # volume_id → Label3D
var _focused_volume: StringName = &"knowledge"
var _shim: Node = null
var _portals: Node3D = null            # SpacePortals (ADR-2166): enter a volume, the rest become portals
var _splat: Node3D = null              # SplatVolume (ADR-2170): in the arrangement, never in _volumes or VOLUME_ORDER
var _shim_pending_start: bool = false
# One status line every VOLUME_LOG_SEC: per volume shown/online, drawn nodes
# and edges, and the fit scale, so a live run's log shows what each volume does.
const VOLUME_LOG_SEC: float = 5.0
var _volume_log_accum: float = 0.0


func _log_volumes(delta: float) -> void:
	_volume_log_accum += delta
	if _volume_log_accum < VOLUME_LOG_SEC:
		return
	_volume_log_accum = 0.0
	var parts: PackedStringArray = []
	for vid: StringName in VOLUME_ORDER:
		var v: Node3D = _volumes.get(vid, null)
		var src = _sources.get(vid, null)
		var conn: Node = _conn_for_volume(vid)
		if v == null or src == null:
			continue
		var d: Dictionary = src.demand()
		parts.append("%s[%s%s gen=%d ids=%d n=%d e=%d s=%.5f]" % [vid,
			"shown" if v.visible_state else "hidden",
			"" if conn != null and conn.is_connected_now() else " offline",
			int(conn.generation) if conn != null else -1,
			src.content_ids().size(), int(d["nodes"]), int(d["edges"]), float(v.current_scale())])
	if _link_layer != null:
		parts.append("links[%s drawn=%d unresolved=%d overflow=%d records=%d]" % [
			"on" if _link_layer.is_enabled() else "off", _link_layer.drawn_count(),
			_link_layer.unresolved_count(), _link_layer.overflow_count(), _link_layer.record_count()])
	print("GraphScene volumes: %s" % " ".join(parts))


# A hidden or offline overlay volume must leave nothing pickable: select its
# slot and empty it, so the ray, beams and hulls (which read the active slot's
# render ids) find no node the user cannot see.
func _empty_overlay_slot(src) -> void:
	if _binary_client == null or not _binary_client.has_method("drop_pack_slot"):
		return
	_binary_client.set_pack_slot(src.slot)
	_binary_client.drop_pack_slot(src.slot)


# Release the node grabs in flight: every hand's, or only those held in `vid`
# (its volume went away, hid, or turned into a portal mid-drag).
func _release_grab(vid: StringName = &"") -> void:
	for hand: int in 2:
		if _grab_id[hand] != -1 and (vid == &"" or _grab_vol[hand] == vid):
			_end_grab(hand, false)


# The server ended or refused this drag and drops the rest of it, so the hand holds nothing.
func _let_go_of_refused(node_id: int) -> void:
	for hand: int in 2:
		if _grab_id[hand] == node_id and _shares_ids(_grab_vol[hand]):
			_end_grab(hand, false)
			_pulse(_ctrl_at(hand), 0.2, 0.15)


# The node id held by any hand (the left first), or -1 when both are free. Reads
# that only need "is a node held" (fold, two-hand eligibility) use this.
func _any_grab_id() -> int:
	return _grab_id[0] if _grab_id[0] != -1 else _grab_id[1]


func _is_held(node_id: int) -> bool:
	return node_id >= 0 and (_grab_id[0] == node_id or _grab_id[1] == node_id)


# Held node ids, left hand first; with `only_vol`, only those held in that volume
# (overlays placed through GraphRoot, the knowledge frame, take only its own).
func _held_ids(only_vol: StringName = &"") -> Array[int]:
	var out: Array[int] = []
	for hand: int in 2:
		if _grab_id[hand] != -1 and (only_vol == &"" or _grab_vol[hand] == only_vol):
			out.append(_grab_id[hand])
	return out


# Writes volume `vid`'s refit exclusion set from the nodes held in it (E7): a node the
# hand drags is pinned to the hand, so letting it into the fit chases the hand outward
# (the box refits around the held node, the hand maps to a farther server point, the
# node moves, and so on). Called wherever a grab begins or ends.
func _sync_grab_exclusion(vid: StringName) -> void:
	var src = _sources.get(vid, null)
	if src == null or not ("grabbed_ids" in src):
		return
	src.grabbed_ids = PackedInt32Array(_held_ids(vid))


## The world frame (graph units → world) that places node `node_id` for overlays
## such as the focus marker: the Content transform of the volume holding it, or
## of the volume the ray last targeted it in, else GraphRoot's (knowledge).
func focus_frame_for(node_id: int) -> Transform3D:
	var vid: StringName = _focus_volume_of(node_id)
	if vid != &"":
		return _content_xf(vid)
	return graph_root.global_transform if graph_root != null else Transform3D.IDENTITY


# The volume holding `node_id`, or the one the ray last targeted it in; &"" if neither.
func _focus_volume_of(node_id: int) -> StringName:
	for hand: int in 2:
		if node_id >= 0 and _grab_id[hand] == node_id:
			return _grab_vol[hand]
	if node_id >= 0 and node_id == _last_targeted_id:
		return _last_targeted_vol
	return &""


# --- Spatial-volume UX (UX contract features 1-5) ------------------------------
#
# Trigger: one press per pull (`_press`), on at TRIGGER_PICK (the Rust policy's own
# grab threshold) and off below GRAB_RELEASE, tracked whether or not the ray is on a
# panel. The press is resolved once, on its rising edge, and belongs to that claim
# until release: radial menu / HUD > link (when nearer than the node) > node > frame >
# nothing. Everything else that reads the trigger (panel clicks, node grabs, the agent
# arbiter) acts on the same edge, so a held trigger swept over a button, a node or an
# agent does nothing. A node selects and focuses its box; a link follows to its far end
# (focus, select, bring to front); a frame focuses its box. While a hand's claim
# is a link, or a frame or node outside the overlay volume, the Rust node drag
# does not run for that hand, so a press never both selects one thing and drags
# another. Drag stays knowledge-only (E9).
#
# Grip: HUD grab (proximity, _update_hud_grab) > corner handle (resize) > frame
# (move) > two-hand arrangement gesture. A one-hand box grip waits
# BOX_GRIP_GRACE_SEC before it claims the hand: the ring fills most of the view,
# so without the grace a two-hand squeeze that lands one grip a frame early would
# always grab a box instead.

const TRIGGER_PICK: float = 0.7          # == interaction.rs ACTIVATION_THRESHOLD
const GRIP_BOX_ENGAGE: float = 0.7
const GRIP_BOX_RELEASE: float = 0.5
const BOX_GRIP_GRACE_SEC: float = 0.15
## Ray-to-corner reach for a handle pick, metres (frame_picker's default).
const BOX_HANDLE_RADIUS_M: float = 0.04
## Markers drawn on the selection and its linked counterparts.
const HIGHLIGHT_MAX: int = 16
const HIGHLIGHT_RADIUS_M: float = 0.022
const HIGHLIGHT_COLOUR := Color(1.0, 0.85, 0.35)
const SELECTION_LABEL_LIFT_M: float = 0.06
# Optional local snapshot of the single-node trial, keyed by public ontology page.
var _phrase_by_page: Dictionary = {}

## One squeeze of a trigger or grip, with hysteresis. `edge` is true only on the frame
## it begins. A squeeze held through a tracking dropout ends, and does not begin again
## until the control has been seen let go.
class HoldState:
	extends RefCounted
	var down: bool = false
	var edge: bool = false
	var ready: bool = false

	func step(value: float, tracked: bool, on_at: float, off_below: float) -> void:
		edge = false
		if not tracked:
			down = false
			ready = false
		elif value < off_below:
			down = false
			ready = true
		elif ready and value >= on_at:
			down = true
			ready = false
			edge = true

	## Held, but not by a press this state counts (it outlived a dropout).
	func stale(value: float, off_below: float) -> bool:
		return not down and not ready and value >= off_below


# Per hand (0 left, 1 right): the trigger and grip squeezes, stepped once per frame.
var _press: Array[HoldState] = [HoldState.new(), HoldState.new()]
var _grip: Array[HoldState] = [HoldState.new(), HoldState.new()]
# Per hand: the press's owner ("" = unowned or no press held) and, for a node or frame
# claim, its volume. Kinds: "hud", "radial", "link", "node", "frame", "agent", "none",
# and "used" (a double-click that opened a document).
var _trigger_claim: Array[String] = ["", ""]
var _trigger_claim_vol: Array[StringName] = [&"", &""]
var _box_grab_ctrl: Node3D = null
var _box_grab_vid: StringName = &""
var _box_grab_resize: bool = false
var _box_grab_g0: Transform3D = Transform3D.IDENTITY   # volume global at grab start
var _box_grab_p0: Vector3 = Vector3.ZERO               # world hit point at grab start
var _box_grab_dist: float = 0.0                        # hit distance along the ray
var _box_pending_ctrl: XRController3D = null
var _box_pending_t: float = 0.0
var _box_pending_hit: Dictionary = {}
# The selection: one node in one volume, plus the highlight list (selection
# first, then link ends and counterparts), preallocated to HIGHLIGHT_MAX.
var _sel_volume: StringName = &""
var _sel_conn: StringName = &""
var _sel_node: int = -1
var _hl_count: int = 0
var _hl_vol: Array[StringName] = []
var _hl_conn: Array[StringName] = []
var _hl_node := PackedInt32Array()
var _highlight_marks: MultiMeshInstance3D = null
var _selection_label: Label3D = null


## Trigger precedence (contract): "hud" > "link" when its distance is below the
## node's > "node" > "frame" > "none". Hits use the pickers' shapes ({} = miss).
static func resolve_trigger(hud_hit: bool, link: Dictionary, node: Dictionary, frame: Dictionary) -> String:
	if hud_hit:
		return "hud"
	var node_d: float = float(node.get("distance", INF)) if not node.is_empty() else INF
	if not link.is_empty() and float(link.get("distance", INF)) < node_d:
		return "link"
	if not node.is_empty():
		return "node"
	if not frame.is_empty():
		return "frame"
	return "none"


## Grip precedence (contract): "hud" > "handle" > "frame" > "two_hand" > "none".
## `frame` is a frame_picker hit ({} = miss).
static func resolve_grip(hud_grab: bool, frame: Dictionary, two_hand: bool) -> String:
	if hud_grab:
		return "hud"
	if not frame.is_empty():
		if str(frame.get("part", "")) == "handle" and int(frame.get("handle", -1)) >= 0:
			return "handle"
		return "frame"
	if two_hand:
		return "two_hand"
	return "none"


## True when a volume's connection serves node drag (BackendCaps.DRAG): the two
## VisionClaw volumes (knowledge, ontology) do; codescape does not (ADR-2158 E9).
static func volume_serves_drag(volume_id: StringName) -> bool:
	var b: Dictionary = VOLUME_BINDINGS.get(volume_id, {})
	if b.is_empty():
		return false
	return BackendCaps.supports(BackendCaps.for_mode(String(b["conn"])), BackendCaps.DRAG)


## True when a hand's trigger claim keeps the Rust node drag off that hand: a
## link, a panel, an agent or a spent double-click, or a node or frame in a volume
## whose connection does not serve DRAG
## (codescape). A node or frame claim in a VisionClaw volume leaves the drag
## alone: the Rust policy's 5 cm tube may catch a node the picker's cone missed.
## (`_overlay` is kept for the old call shape; every VisionClaw volume drags.)
static func claim_blocks_drag(kind: String, volume_id: StringName, _overlay: StringName = &"") -> bool:
	if kind in ["link", "hud", "radial", "agent", "used"]:
		return true
	if kind == "node" or kind == "frame":
		return not volume_serves_drag(volume_id)
	return false


## ADR-2166: a node is grabbed in the entered space, or in ring view when no
## space is entered. `entered` is the entered volume's id (&"" in ring view);
## pointing into a portal from inside a room never grabs.
static func grab_volume_allowed(volume_id: StringName, entered: StringName, guest: StringName = &"") -> bool:
	return entered == &"" or volume_id == entered or (guest != &"" and volume_id == guest)


## World transform of a box moved by a ray grab: the box translates with the
## point the ray grabbed (`p0` at the start, `p` now) and keeps its rotation.
static func box_drag_global(g0: Transform3D, p0: Vector3, p: Vector3) -> Transform3D:
	return Transform3D(g0.basis, g0.origin + (p - p0))


func _hand_of(controller: Node3D) -> int:
	return 0 if controller == left_controller else 1


func _ctrl_at(hand: int) -> XRController3D:
	return left_controller if hand == 0 else right_controller


func _ctrl_float(controller: Node3D, action: StringName) -> float:
	var xc := controller as XRController3D
	if not _hand_tracked(xc):
		return 0.0
	return xc.get_float(action)


func _focus_volume(vid: StringName) -> void:
	if vid != _focused_volume and _volumes.has(vid):
		_on_volume_action("volume_focus:%s" % vid)


# Ray against every visible volume's box. Handles win over faces.
func _pick_frame(origin: Vector3, dir: Vector3) -> Dictionary:
	return FramePicker.pick(origin, dir, _volumes, BOX_HANDLE_RADIUS_M, RoomSize.ray_reach(_room_corner()))


# The node under the ray in any visible, online volume: the one the hover shows and a grab
# would take, by the same rule (interaction.rs `reach`). Where the wearer is comes before
# other volumes, and a node in hand is passed over.
func _pick_volume_node(origin: Vector3, dir: Vector3) -> Dictionary:
	if _interaction == null or not _interaction.has_method("pick_sized"):
		return VolumePicker.pick(origin, dir, _volumes, _sources, 1.5, RoomSize.ray_reach(_room_corner()))
	if dir.length_squared() < 1.0e-12:
		return {}
	_reach_across_the_room()
	var hit: Dictionary = {}
	var here: Array[StringName] = []
	var rest: Array[StringName] = []
	var entered: StringName = _entered_volume()
	for vid: StringName in _volumes:
		(here if grab_volume_allowed(vid, entered, _merged_guest()) else rest).append(vid)
	for vols: Array[StringName] in [here, rest]:
		var merged: Array = _merge_grab_candidates(vols, _grab_id[0], _grab_id[1])
		var world: PackedVector3Array = merged[1]
		var i: int = _interaction.pick_sized(origin, dir, world, _grab_eval_ends, _grab_eval_radii)
		if i < 0:
			continue
		var vid: StringName = _grab_eval_vols[_grab_eval_ends.bsearch(i, false)]
		hit = {"volume": vid, "conn": StringName(String(_sources[vid].conn.conn_id)), "node_id": merged[0][i],
				"world_pos": world[i], "distance": (world[i] - origin).dot(dir.normalized())}
		break
	_forget_candidates()
	return hit


# A drawn cross-volume link under the ray ({} when links are off).
func _pick_link(origin: Vector3, dir: Vector3) -> Dictionary:
	if _link_layer == null or not _link_layer.is_enabled():
		return {}
	return LinkPicker.pick(origin, dir, _link_layer, 0.02, RoomSize.ray_reach(_room_corner()))


# The rays of the Rust side reach as far as the pickers' here.
func _reach_across_the_room() -> void:
	var reach: float = RoomSize.ray_reach(_room_corner())
	if _interaction.has_method("set_max_distance"):
		_interaction.set_max_distance(reach)
	# An agent is chosen by click or stare in the arbiter, which has a reach of its own.
	if _selection != null and _selection.has_method("set_max_distance"):
		_selection.set_max_distance(reach)


# Corner to corner of the room one stands in, metres; 0 outside.
func _room_corner() -> float:
	return _portals.room_corner() if _portals != null else 0.0


# How wide the room is that one stands in, as the hands have it, metres; 0 outside.
func _room_width_now() -> float:
	return _portals.room_width_now() if _portals != null else 0.0


# Whether `controller` is tracking (split out so tests can script it). `get_is_active`
# stays true for a controller that has lost tracking: its ray is then wherever it last was,
# so nothing it presses or holds counts.
func _hand_tracked(controller: XRController3D) -> bool:
	return controller != null and controller.get_is_active() and controller.get_has_tracking_data()


# Steps both hands' trigger and grip squeezes. First in the frame, so every reader
# below sees the same edge. A press that ends gives up its claim.
func _update_presses() -> void:
	for hand: int in 2:
		var controller: XRController3D = _ctrl_at(hand)
		var tracked: bool = _hand_tracked(controller)
		_press[hand].step(_controller_trigger(controller), tracked, TRIGGER_PICK, GRAB_RELEASE)
		_grip[hand].step(_ctrl_float(controller, &"grip"), tracked, GRIP_BOX_ENGAGE, GRIP_BOX_RELEASE)
		if not _press[hand].down:
			_set_claim(hand, "")


func _set_claim(hand: int, kind: String, vid: StringName = &"") -> void:
	_trigger_claim[hand] = kind
	_trigger_claim_vol[hand] = vid


# Controllers in the order a panel should consider them: the hand whose press the panel
# owns, then a hand pressing this frame, then the right, then the left. A press thus
# always reaches the panel it was aimed at, whichever hand hovers there too.
func _pointer_order(owner_kind: String) -> Array[XRController3D]:
	var out: Array[XRController3D] = []
	for pass_no: int in 3:
		for hand: int in [1, 0]:
			var c: XRController3D = _ctrl_at(hand)
			if c == null or out.has(c):
				continue
			if pass_no == 2 or (pass_no == 0 and owner_kind != "" and _trigger_claim[hand] == owner_kind) \
					or (pass_no == 1 and _press[hand].edge):
				out.append(c)
	return out


func _update_volume_trigger() -> void:
	for hand: int in 2:
		var controller: XRController3D = _ctrl_at(hand)
		if controller == null or not _press[hand].edge or _trigger_claim[hand] != "":
			continue
		if _two_hand_active or _grab_id[hand] != -1:
			continue
		trigger_pick(controller.global_position, -controller.global_transform.basis.z, _ray_on_panel(controller), hand)


# True when the wand's ray is on the HUD or the open radial menu, even if the other hand
# is the one driving it.
func _ray_on_panel(controller: XRController3D) -> bool:
	if controller == _hud_pointer_controller or controller == _radial_pointer_controller:
		return true
	if hud != null and _panel_ray_distance(controller, hud.get_node_or_null("HudPanel") as Node3D, HUD_QUAD_W, HUD_QUAD_H) != INF:
		return true
	return _radial != null and _radial.visible \
			and _panel_ray_distance(controller, _radial.get_node_or_null("MenuPanel") as Node3D, RADIAL_QUAD, RADIAL_QUAD) != INF


# Spare reach of the grab tube beyond a node's radius: at the largest radius (3 cm) the
# tube is the Rust policy's own 5 cm.
const GRAB_TUBE_MARGIN_M: float = 0.02
# Smallest focus ring (4.5 cm across): a ring drawn tight on a 5 mm node is lost.
const FOCUS_RING_MIN_SCALE: float = 0.25


# The world radius (metres) of a node of drawn scale 1 in volume `vid`.
func _node_radius(vid: StringName) -> float:
	var src = _sources.get(vid, null)
	return float(src.node_radius) if src != null and "node_radius" in src else ConnectionVolumeSource.NODE_RADIUS_MAX_M


# Scale of marks authored for the largest radius when drawn in volume `vid`.
func _mark_scale(vid: StringName) -> float:
	return _node_radius(vid) / ConnectionVolumeSource.NODE_RADIUS_MAX_M


## Scale of the focus ring around `node_id`, in the volume focus_frame_for places it in.
func focus_ring_scale(node_id: int) -> float:
	return maxf(_mark_scale(_focus_volume_of(node_id)), FOCUS_RING_MIN_SCALE)


# Metres along the ray to the nearest agent it passes within `radius` of, or INF.
func _agent_distance(origin: Vector3, dir: Vector3, radius: float = AGENT_CORE_RADIUS) -> float:
	var agent_id: String = _agent_on_ray(origin, dir, radius)
	if agent_id.is_empty():
		return INF
	return ((_agents[agent_id] as Node3D).global_position - origin).dot(dir.normalized())


# The nearest agent the ray passes within `radius` of, or "". A body drawn smaller is as much
# smaller to hit.
func _agent_on_ray(origin: Vector3, dir: Vector3, radius: float) -> String:
	var d: Vector3 = dir.normalized()
	var best: float = INF
	var found: String = ""
	for agent_id: String in _agents:
		var agent: Node3D = _agents[agent_id]
		var to: Vector3 = agent.global_position - origin
		var along: float = to.dot(d)
		if along > 0.0 and along < best and (to - d * along).length() <= radius * agent.body_scale():
			best = along
			found = agent_id
	return found


## Resolves and applies one trigger press along a world ray (UX features 1-3),
## and records it as `hand`'s claim. Returns the claim kind.
func trigger_pick(origin: Vector3, dir: Vector3, hud_hit: bool, hand: int) -> String:
	var node: Dictionary = {}
	var link: Dictionary = {}
	var frame: Dictionary = {}
	if not hud_hit:
		node = _pick_volume_node(origin, dir)
		link = _pick_link(origin, dir)
		if node.is_empty():
			frame = _pick_frame(origin, dir)
	var kind: String = resolve_trigger(hud_hit, link, node, frame)
	# One press, one selection: an agent body nearer than the node or link takes the
	# press (the arbiter resolves it); otherwise the node or link does.
	if kind == "node" or kind == "link":
		var hit_d: float = float((node if kind == "node" else link).get("distance", INF))
		if _agent_distance(origin, dir) < hit_d:
			kind = "agent"
	match kind:
		"node":
			_set_claim(hand, kind, node.get("volume", &""))
		"frame":
			_set_claim(hand, kind, frame.get("volume", &""))
		_:
			_set_claim(hand, kind)
	apply_trigger(kind, node, link, frame)
	return kind


## Applies a resolved trigger press. Split from `trigger_pick` so tests can
## drive it with picker-shaped results.
func apply_trigger(kind: String, node: Dictionary, link: Dictionary, frame: Dictionary) -> void:
	match kind:
		"node":
			select_volume_node(StringName(node["volume"]), StringName(node["conn"]), int(node["node_id"]))
		"link":
			var far: Dictionary = LinkPicker.far_end(link)
			if far.is_empty():
				return
			var ends: Array = [link.get("from", {}), link.get("to", {})]
			select_volume_node(StringName(far["volume"]), StringName(far["conn"]), int(far["node_id"]), ends)
			# Never while a node is in hand: the ease moves the held node's volume under
			# it and the node slides across server space (ADR-2172 F8).
			if _arrangement != null and _any_grab_id() == -1:
				_bring_to_front(StringName(far["volume"]))
		"frame":
			_focus_volume(StringName(frame["volume"]))


# With Reduce motion on, the boxes change places at once instead of sweeping past.
func _bring_to_front(vid: StringName) -> void:
	_arrangement.bring_to_front(vid, 0.0 if _reduced_motion else VolumeArrangementScript.FRONT_EASE_SEC)


## Selects wire id `node_id` of connection `conn_id` in volume `vid`: focuses
## the box, clears every other box's selection, highlights the node, its links
## and their far ends (plus `extra` {volume, conn, node_id} ends), and shows its
## label from that volume's own connection.
func select_volume_node(vid: StringName, conn_id: StringName, node_id: int, extra: Array = []) -> void:
	var v: Node3D = _volumes.get(vid, null)
	if v == null or node_id < 0:
		return
	_focus_volume(vid)
	for id: StringName in _volumes:
		if id != vid and int(_volumes[id].selected_node) >= 0:
			_volumes[id].select(&"", -1)
	v.select(conn_id, node_id)
	_sel_volume = vid
	_sel_conn = conn_id
	_sel_node = node_id
	_ensure_highlight_nodes()
	_hl_count = 0
	_add_highlight(vid, conn_id, node_id)
	var keys: Array = [{"conn": conn_id, "node_id": node_id}]
	for e: Variant in extra:
		var d: Dictionary = e
		if d.is_empty():
			continue
		_add_highlight(StringName(d["volume"]), StringName(d["conn"]), int(d["node_id"]))
		keys.append({"conn": StringName(d["conn"]), "node_id": int(d["node_id"])})
	if _link_layer != null:
		_link_layer.set_highlight(keys)
		for c: Variant in _link_layer.highlighted_counterparts(keys[0]):
			var cd: Dictionary = c
			_add_highlight(StringName(cd["volume"]), StringName(cd["conn"]), int(cd["node_id"]))
	var conn: Node = _conns.get(conn_id, null)
	var label: String = ""
	if conn != null and conn.client != null and conn.client.has_method("label_of"):
		label = str(conn.client.label_of(node_id))
	if label.is_empty():
		label = "#%d" % node_id
	var vname: String = str(VOLUME_BINDINGS.get(vid, {}).get("name", String(vid)))
	if _selection_label != null:
		_selection_label.text = _trial_phrase(vid, label)
	if hud != null and hud.has_method("set_selection_info"):
		hud.set_selection_info(vname, label)
	_tell_selected_page()
	_write_selection_highlight()
	_update_highlight_marks()


## Drops the selection, the link highlight and the markers.
func clear_volume_selection() -> void:
	for id: StringName in _volumes:
		if int(_volumes[id].selected_node) >= 0:
			_volumes[id].select(&"", -1)
	_sel_volume = &""
	_sel_conn = &""
	_sel_node = -1
	_hl_count = 0
	if _link_layer != null:
		_link_layer.set_highlight([])
	if _highlight_marks != null:
		_highlight_marks.multimesh.visible_instance_count = 0
	if _selection_label != null:
		_selection_label.visible = false
	if hud != null and hud.has_method("set_selection_info"):
		hud.set_selection_info("", "")
	_tell_selected_page()
	_write_selection_highlight()


# Find › Questions can go through those about the selected page (ADR-2282, point 9). Only VisionClaw's
# nodes stand for pages, and not all of them do.
func _tell_selected_page() -> void:
	if hud == null or hud.get("candidates") == null:
		return
	var conn: Node = _conns.get(_sel_conn, null) if _sel_conn == CandidateMark.CONN and _sel_node >= 0 else null
	var known: bool = conn != null and conn.client != null and conn.client.has_method("meta_id_of")
	hud.candidates.set_page(str(conn.client.meta_id_of(_sel_node)) if known else "")


func _add_highlight(vid: StringName, conn_id: StringName, node_id: int) -> void:
	if _hl_count >= HIGHLIGHT_MAX:
		return
	for i: int in _hl_count:
		if _hl_conn[i] == conn_id and _hl_node[i] == node_id and _hl_vol[i] == vid:
			return
	_hl_vol[_hl_count] = vid
	_hl_conn[_hl_count] = conn_id
	_hl_node[_hl_count] = node_id
	_hl_count += 1


func _ensure_highlight_nodes() -> void:
	if _highlight_marks != null:
		return
	_hl_vol.resize(HIGHLIGHT_MAX)
	_hl_conn.resize(HIGHLIGHT_MAX)
	_hl_node.resize(HIGHLIGHT_MAX)
	var mesh := SphereMesh.new()
	mesh.radius = HIGHLIGHT_RADIUS_M
	mesh.height = HIGHLIGHT_RADIUS_M * 2.0
	mesh.radial_segments = 12
	mesh.rings = 6
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	mat.albedo_color = Color(HIGHLIGHT_COLOUR, 0.55)
	mat.render_priority = HELD_RENDER_PRIORITY
	mesh.material = mat
	var mm := MultiMesh.new()
	mm.transform_format = MultiMesh.TRANSFORM_3D
	mm.mesh = mesh
	mm.instance_count = HIGHLIGHT_MAX
	mm.visible_instance_count = 0
	_highlight_marks = MultiMeshInstance3D.new()
	_highlight_marks.name = "SelectionMarks"
	_highlight_marks.multimesh = mm
	_highlight_marks.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	add_child(_highlight_marks)
	_selection_label = Label3D.new()
	_selection_label.name = "SelectionLabel"
	_selection_label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	_selection_label.pixel_size = 0.0015
	_selection_label.font_size = 40
	_selection_label.outline_size = 8
	_selection_label.modulate = HIGHLIGHT_COLOUR
	_selection_label.no_depth_test = true
	_selection_label.vertical_alignment = VERTICAL_ALIGNMENT_TOP
	_selection_label.visible = false
	_selection_label.add_to_group(TextBatch.GROUP)
	add_child(_selection_label)


# Every frame while something is selected: markers follow their nodes through
# each volume's drawn Content transform. A marker whose volume is hidden is
# collapsed. Writes HIGHLIGHT_MAX transforms at most; allocates nothing.
func _update_highlight_marks() -> void:
	if _highlight_marks == null:
		return
	var mm: MultiMesh = _highlight_marks.multimesh
	mm.visible_instance_count = _hl_count
	if _hl_count == 0:
		_selection_label.visible = false
		return
	for i: int in _hl_count:
		var v: Node3D = _volumes.get(_hl_vol[i], null)
		var conn: Node = _conns.get(_hl_conn[i], null)
		if v == null or conn == null or not v.visible_state:
			mm.set_instance_transform(i, Transform3D(Basis.IDENTITY.scaled(Vector3.ONE * 1.0e-4), Vector3.ZERO))
			if i == 0:
				_selection_label.visible = false
			continue
		var p: Vector3 = v.world_from_content(conn.node_position(_hl_node[i]))
		mm.set_instance_transform(i, Transform3D(Basis.IDENTITY.scaled(Vector3.ONE * _mark_scale(_hl_vol[i])), p))
		if i == 0:
			_selection_label.position = p + Vector3.DOWN * (_node_radius(_hl_vol[i]) + SELECTION_LABEL_LIFT_M)
			_selection_label.visible = not _selection_label.text.is_empty()


# A connection's wire ids are only valid within one generation: a new topology
# or a disconnect on the selection's connection clears it.
func _clear_selection_for_conn(conn_id: StringName) -> void:
	if _sel_node >= 0 and _sel_conn == conn_id:
		clear_volume_selection()
		return
	for i: int in _hl_count:
		if _hl_conn[i] == conn_id:
			clear_volume_selection()
			return


# --- box grip: move and resize (feature 4) --------------------------------------

func _update_box_grip(delta: float) -> void:
	if _box_grab_ctrl != null:
		if _ctrl_float(_box_grab_ctrl, &"grip") < GRIP_BOX_RELEASE:
			_end_box_grip()
		else:
			drive_box_grip()
		return
	if not _worn or _two_hand_active or _hud_grab_controller != null:
		_box_pending_ctrl = null
		return
	if _box_pending_ctrl != null:
		var other: XRController3D = right_controller if _box_pending_ctrl == left_controller else left_controller
		if other != null and _ctrl_float(other, &"grip") >= GRIP_MANIP_ENGAGE:
			_box_pending_ctrl = null  # both grips: the two-hand gesture's
		elif _ctrl_float(_box_pending_ctrl, &"grip") < GRIP_BOX_RELEASE:
			_box_pending_ctrl = null
		else:
			_box_pending_t += delta
			if _box_pending_t >= BOX_GRIP_GRACE_SEC:
				var ctrl: XRController3D = _box_pending_ctrl
				_box_pending_ctrl = null
				begin_box_grip(ctrl, _box_pending_hit)
		return
	for hand: int in 2:
		var controller: XRController3D = _ctrl_at(hand)
		# A squeeze pointed at a panel was not for the box behind it.
		if controller == null or not _grip[hand].edge or _ray_on_panel(controller):
			continue
		var hit: Dictionary = _pick_frame(controller.global_position, -controller.global_transform.basis.z)
		var kind: String = resolve_grip(false, hit, false)
		if kind == "handle" or kind == "frame":
			_box_pending_ctrl = controller
			_box_pending_t = 0.0
			_box_pending_hit = hit
			return


## Starts a box grip from a frame_picker hit: a handle begins a resize, a frame
## a move. Focuses the box either way (the handles draw on the focused box).
# While a space is entered the portal ring is laid out by SpacePortals: no single box is
# moved or resized until the user leaves. That includes the dim back, when the space is
# already marked left but the ring is not yet restored. Both grips still take the whole.
func _ring_locked() -> bool:
	return _portals != null and (_portals.is_entered() or _portals.arrangement_locked() \
			or _portals.is_transitioning())


func begin_box_grip(ctrl: Node3D, hit: Dictionary) -> void:
	if ctrl == null or hit.is_empty() or _arrangement == null:
		return
	if not _worn or _ring_locked():
		return
	var vid := StringName(hit["volume"])
	var v: Node3D = _volumes.get(vid, null)
	if v == null or not v.visible_state:
		return
	# A box that holds a node does not move or resize under it (ADR-2172 F8).
	if not _held_ids(vid).is_empty():
		return
	_focus_volume(vid)
	if resolve_grip(false, hit, false) == "handle":
		v.begin_resize(int(hit["handle"]), ctrl)
		if not v.is_resizing():
			return
		_box_grab_resize = true
	else:
		_box_grab_resize = false
		# Distance from the press-time hit; the grabbed point from the pose at
		# engage, so the wand's travel during the grace (and the squeeze jolt)
		# never jumps the box on the first drive.
		var hit_p: Vector3 = hit.get("world_pos", v.global_position)
		_box_grab_dist = float(hit.get("distance", ctrl.global_position.distance_to(hit_p)))
		_box_grab_g0 = v.global_transform
		_box_grab_p0 = ctrl.global_position - ctrl.global_transform.basis.z * _box_grab_dist
		_arrangement.mark_moved(vid)
	_box_grab_ctrl = ctrl
	_box_grab_vid = vid
	if ctrl is XRController3D:
		_pulse(ctrl, 0.4, 0.05)


## One frame of a held box grip: a resize follows the hand, a move carries the
## box with the grabbed point on the ray. The move is applied in the
## arrangement's frame, so the arrangement scale never leaks into the box.
func drive_box_grip() -> void:
	var v: Node3D = _volumes.get(_box_grab_vid, null)
	if v == null or not v.visible_state or _box_grab_ctrl == null:
		_end_box_grip()
		return
	if _box_grab_resize:
		v.update_resize(_box_grab_ctrl)
		return
	var origin: Vector3 = _box_grab_ctrl.global_position
	var dir: Vector3 = -_box_grab_ctrl.global_transform.basis.z
	var g: Transform3D = box_drag_global(_box_grab_g0, _box_grab_p0, origin + dir * _box_grab_dist)
	_arrangement.move_volume(_box_grab_vid, _arrangement.global_transform.affine_inverse() * g)


func _end_box_grip() -> void:
	if _box_grab_resize:
		var v: Node3D = _volumes.get(_box_grab_vid, null)
		if v != null:
			v.end_resize()
	var held: bool = _box_grab_ctrl != null
	_box_grab_ctrl = null
	_box_grab_vid = &""
	_box_grab_resize = false
	_box_pending_ctrl = null
	if held:
		_sync_back()


## "Reset layout" (and the arrangement half of it): every box back on its ring
## slot at its default size.
func reset_volume_layout() -> void:
	_release_grab()  # the boxes jump: a held node would be carried across the graph
	_end_box_grip()
	if _portals != null:
		_portals.force_leave()
	if _arrangement != null:
		_arrangement.reset_default(true)
	_sync_back()



# The cross-volume link layer (ADR-2164): one MultiMesh in world space whose
# endpoints the volumes map from graph units. On/off is the per-build-type
# preference (xr_prefs.gd); the HUD shows its counts.
func _build_link_layer() -> void:
	_link_layer = LinkLayerScript.new()
	_link_layer.name = "LinkLayer"
	add_child(_link_layer)
	_link_layer.counts_changed.connect(_on_link_counts)
	_set_cross_links(XrPrefs.cross_volume_links(), false)


func _set_cross_links(on: bool, persist: bool = true) -> void:
	if persist:
		XrPrefs.set_cross_volume_links(on)
	if _link_layer != null:
		_link_layer.set_enabled(on)
	if hud != null and hud.has_method("set_cross_links"):
		hud.set_cross_links(on)


func _on_link_counts(drawn: int, unresolved: int, overflow: int) -> void:
	if hud != null and hud.has_method("set_link_counts"):
		hud.set_link_counts(drawn, unresolved, overflow)


# §7.4/§7.5: the layer rebuilds its endpoints on every tick, after the volumes and packs
# have moved this frame; the records are rebuilt when their inputs moved.
func _tick_links(delta: float) -> void:
	if _link_layer == null:
		return
	_link_join_accum += delta
	if _link_join_accum >= LINK_JOIN_SEC:
		_link_join_accum = 0.0
		_rebuild_links()
	var slots: Dictionary = {}
	for vid: Variant in _sources:
		slots[vid] = int(_sources[vid].slot)
	_link_layer.tick(delta, _volumes, _conns, slots)


func _rebuild_links() -> void:
	if _vc_conn == null or not _vc_conn.is_connected_now():
		return
	var ids_by_volume := {}
	for vid: StringName in [&"knowledge", &"ontology"]:
		var src = _sources.get(vid, null)
		ids_by_volume[vid] = src.content_ids() if src != null else PackedInt32Array()
	var cs_up: bool = _cs_conn != null and _cs_conn.is_connected_now()
	var sig: Array = [_vc_conn.generation, _cs_conn.generation if cs_up else -1,
		(ids_by_volume[&"knowledge"] as PackedInt32Array).size(), (ids_by_volume[&"ontology"] as PackedInt32Array).size()]
	if sig == _link_sig:
		return
	_link_sig = sig
	_link_layer.set_records("bridge", BridgeLinkSource.records(_vc_conn, ids_by_volume))
	# Annotations need both connections up and in their current generations (ADR-2159).
	if cs_up and _binary_client != null and _binary_client.has_method("join_code_links"):
		var res: Dictionary = _binary_client.join_code_links(_cs_conn.client, _cs_conn.generation, _vc_conn.generation)
		_link_layer.set_records("annotates", res.get("records", []))
		_link_layer.set_unresolved("annotates", int(res.get("unresolved", 0)))
	else:
		_link_layer.set_records("annotates", [])
		_link_layer.set_unresolved("annotates", 0)


# The memory cloud stays world furniture (ADR-2158 D4): it hangs off its own
# root, placed once per VisionClaw topology, not off a volume.
var _cloud_root: Node3D = null
var _cloud_placed: bool = false
# Cross-volume links (ADR-2164; §7.4-§7.8). Records are rebuilt at LINK_JOIN_SEC
# while their inputs (generations, drawn ids) change: class codes ride position
# frames, so a join at topology time alone would find nothing resolved.
const LINK_JOIN_SEC: float = 1.0
var _link_layer: Node3D = null
var _link_join_accum: float = 0.0
var _link_sig: Array = []
const DEFAULT_ROOM_URN := "urn:visionclaw:room:sha256-12-deadbeefcafe"
const DEFAULT_DISPLAY_NAME := AvatarScript.DEFAULT_DISPLAY_NAME

# RES-a / ADR-130 D3 liveness canary the on-device selection loop fires once,
# the first time the selection arbiter resolves a non-origin agent-node
# selection. Recorded via POST /api/canary/observe/{id} (unauthenticated JSON).
const CANARY_M4_RAY := "CANARY-VC-M4-RAY"

# The VisionClaw connection's client: every VisionClaw-only feature (fold, query,
# hulls, agents, labels, memory cloud framing) reads it. Codescape has its own
# client inside _cs_conn and never shares this one.
var _binary_client: RefCounted = null
var _presence_client: RefCounted = null
var _interaction: RefCounted = null
var _lod_policy: RefCounted = null
var _voice_router: RefCounted = null
var _proxemics: RefCounted = null
var _selection: RefCounted = null
var _gaze_tracker: RefCounted = null
var _nostr_auth: RefCounted = null
# True when the headset has a key of its own (XR_NOSTR_SECRET, or the one it made). Without one
# it has no sign-in at all, and says so.
var _nostr_secret_present: bool = false
var _write_takes: String = Refusal.ADMIN   # the role the write under way takes

# Agent embodiments (M3), keyed by agent id, distinct from human peer _avatars.
var _agents: Dictionary = {}
var _agent_order: PackedStringArray = PackedStringArray()
var _agent_cases: Dictionary = {}  # agent_id -> {case_id, summary}
# Integer handles bridge String agent ids to the Rust arbiter's u32 candidate
# ids. Handles start at 1 so 0 stays reserved for "no selection".
var _agent_by_handle: Dictionary = {}  # int handle -> agent_id
var _next_handle: int = 1
# Proxemics re-solve memo: last user pose + agent count the arc was solved for.
var _last_solve_pos: Vector3 = Vector3.ZERO
var _last_solve_forward: Vector3 = Vector3.FORWARD
var _last_solve_count: int = -1
var _eye_gaze_supported: bool = false
# Once-per-frame LOD recompute decision, set by _update_lod, read by _update_agents.
var _lod_recompute: bool = false

var _avatars: Dictionary = {}
var _start: StartSpot = StartSpot.new()
# Node positions/targets, colours, centrality and edge selection live in the Rust
# render store (BinaryProtocolClient): it owns the hunt and packs the MultiMesh
# buffers, so no per-node graph state is mirrored in GDScript (PRD-008 perf).

# LOD-selected drawn node ids (topology-biased, budget-capped). Cached and only
# recomputed when the selection domain changes (visuals/topology/budget) — the
# per-frame buffer build reuses it. Passed straight to build_node_buffer.
var _selection_dirty: bool = true
# Per-hand node grab (index 0 = left, 1 = right; two nodes can be held at once,
# one per hand, each in its own volume). A hand's id is -1 when it holds nothing;
# `_grab_target` is the server-space point the Rust hunt pins that node to each
# frame so it tracks the wand. Written by _begin_grab / _drive_grab / _end_grab.
var _grab_id: Array[int] = [-1, -1]
var _grab_vol: Array[StringName] = [&"", &""]
const GRAB_MIN_M := 0.2
# A push that outlasts a grab must not turn into flight on trigger release.
var _depth_input: Array[bool] = [false, false]
var _grab_dist: Array[float] = [1.0, 1.0]
# The node's offset from the hand's aim axis, in the hand's own frame (x, y; z is the
# depth, kept in _grab_dist). The Rust tube catches a node up to 5 cm off the axis;
# without this the first drive would pull it onto the axis (a snap of up to 5 cm).
var _grab_lateral: Array[Vector3] = [Vector3.ZERO, Vector3.ZERO]
var _grab_target: Array[Vector3] = [Vector3.ZERO, Vector3.ZERO]
# A press on a node selects it at once, but the server hears of a drag only once the hand
# has meant it: the trigger kept in for DRAG_ARM_SEC, or the node carried past the slop.
# Until then nothing on the shared graph changes.
const DRAG_ARM_SEC: float = 0.3
const DRAG_SLOP_M: float = 0.05
# Far off, a tremble of the hand is more than DRAG_SLOP_M, so there it is an angle.
const DRAG_SLOP_DEG: float = 2.0
# A hold outlives a loss of tracking this short, as a bare hand's does (hand_gesture.rs LOSS_GRACE_S).
const GRAB_BLINK_SEC: float = 0.15
var _grab_sent: Array[bool] = [true, true]
var _grab_age: Array[float] = [0.0, 0.0]
var _grab_lost: Array[float] = [0.0, 0.0]  # seconds without tracking
var _grab_from: Array[Vector3] = [Vector3.ZERO, Vector3.ZERO]  # where the hand had it on the press
# The hand and volume whose candidates the Rust interaction is evaluating right
# now. node_grabbed carries no hand, so _update_interaction sets these just before
# each evaluate_ray (which emits synchronously) and _on_node_grabbed reads them.
var _grab_eval_hand: int = -1
var _grab_eval_vol: StringName = &""
# The merged candidate array being evaluated is one run per volume: run k covers
# [end of run k-1, _grab_eval_ends[k]) and belongs to _grab_eval_vols[k]. A node's
# volume is resolved from its index afterwards (_grab_volume_of), so the merge itself
# writes no per-node map (ADR-2172 F2).
var _grab_eval_ids: PackedInt32Array = PackedInt32Array()
var _grab_eval_vols: Array[StringName] = []
var _grab_eval_ends: PackedInt32Array = PackedInt32Array()
var _grab_eval_radii: PackedFloat32Array = PackedFloat32Array()   # each run's grab tube, metres
var _targeted_now: bool = false   # a ray found a node this frame
var _hovering: bool = false       # the running evaluation is an idle hover
const HOVER_EVERY: int = 4
var _hover_tick: int = 0

# --- Proximity node-label overlay -------------------------------------------
# A small pool of world-space Label3D anchors shown only for the nodes closest to
# the camera, so text stays sparse. World-space (positioned at graph_root xform ×
# server_pos) so text size is constant in metres regardless of the fit scale.
# Pool size is LabelBudget.POOL_SIZE (8 ranked + 4 pinned = 12, ADR-2188 D5).
const LABEL_UPDATE_SEC: float = 0.25          # 4 Hz refresh, not per frame
# Label reach and fade: LabelBudget.LABEL_REACH_M / LABEL_FULL_M (ADR-2188 D5).
const LABEL_TITLE_PX: float = 0.0006          # pixel_size → ~1.9 cm title text
const LABEL_TITLE_FONT: int = 32
const LABEL_DETAIL_FONT: int = 20
const LABEL_DETAIL_OFFSET_M: float = 0.028
# Label overlays with a distance-fade alpha at or below this are treated as not
# showing, so their node does not turn see-through either.
const LABEL_VISIBLE_MIN_A: float = 0.05
var _label_pool: Array = []                   # Array[Node3D] anchors, each Title+Detail
var _text_batch: MultiMeshInstance3D = null   # draws the labels, badges and names in one call
var _crowd: CrowdView = null                  # draws the people's and agents' bodies, one call a part
var _title_picker: RefCounted = ClassDB.instantiate(&"TitlePicker")
var _chores: Array[Callable] = []             # what is still to do of the last label refresh
var _badges_placed: bool = false              # in this step
var _pinned_anchors: Array[Node3D] = []       # labels of the held, selected and hovered nodes
var _label_accum: float = 0.0

var _presence_ws_url: String = ""
var _room_urn: String = ""
var _display_name: String = ""
var _nostr_secret_hex: String = ""
var _guide: Node = null          # connection_guide.gd
var _voice: Node = null          # voice_control.gd, hold to talk (ADR-2262)
var _room: Node = null           # passthrough.gd
var _stick := StickTravel.new()
var _tunnel := TravelTunnel.new()
# The room's socket waits for the wearer's answer about a certificate.
var _room_waits: bool = false
# The room's upgrade was answered 401 or 403, which only the server's owner can change.
var _room_refused: bool = false
# This key's place in the room was taken by a newer session: do not go back in unasked.
var _presence_replaced: bool = false
# The last refusal the user was told of, so that each retry does not repeat it.
var _presence_refusal: int = 0
# Presence (/ws/presence) reconnect state. Each graph connection owns its own
# backoff inside BackendConnection, so no socket's retry can disturb another's.
var _presence_reconnect_attempts: int = 0
var _presence_reconnect_timer: float = -1.0

# One-shot latch for the M4-RAY canary (fires on the first resolved agent
# selection). The HTTPRequest is created in _ready so the POST never blocks the
# scene-tree thread.
var _m4_ray_observed: bool = false
var _observe_http: HTTPRequest = null

var _last_targeted_id: int = -1
# When the ray last reported a node (ms), and the hover last written to a mask.
var _last_targeted_ms: int = -1
var _hover_hl_id: int = -1
var _hover_hl_conn: StringName = &""
var _hover_hl_vol: StringName = &""
var _last_targeted_vol: StringName = &""   # volume the ray last targeted a node in

# Double-click (node-open) detection: two grabs of the same node within the window.
const DOUBLE_CLICK_SEC: float = 0.45
# Per hand (indexed like _grab_id): interleaved presses of the two hands must not
# defeat each other's double-click, and handing a node over is not one (ADR-2172 F6).
var _dc_last_id: Array[int] = [-1, -1]
var _dc_last_time: Array[float] = [0.0, 0.0]
var _dc_clock_ms: Callable = Time.get_ticks_msec   # a test hands in its own

# Movable world-anchored HUD state.
var _hud_grab_controller: XRController3D = null
var _hud_grab_offset: Transform3D = Transform3D.IDENTITY
var _hud_cue: Label3D = null       # "look at the panel" line, fixed to the view
var _hud_cue_left: float = 0.0     # seconds it still shows
var _hud_cue_until_seen: bool = true  # goes as soon as the panel is in view
# A Menu press this long summons the HUD.
const MENU_HOLD_SEC: float = 0.6
var _menu_held: float = 0.0
# Bare hands (ADR-2242). While they are in use the controller nodes listen to them.
var _hands: HandInput = null
var _travel_marker: MeshInstance3D = null
var _xr_focused: bool = true
var _app_paused: bool = false
var _worn: bool = true
var _opened_unworn: bool = false  # both grips were seen open since then

# --- HUD control-panel state (M2+ operator controls) -------------------------
# Physics params tracked locally (server is authoritative but has no read-back on
# this path); seeded to the server's defaults and then
# overwritten by GraphParity's boot read-back of GET /api/settings/physics, so the HUD
# never shows numbers the GPU is not running. Mutated by Spread+/- presses.
var _repel_k: float = PhysicsFields.default_of("repelK")
var _rest_length: float = PhysicsFields.default_of("restLength")
# In LinLog mode the scaling ratio is the repulsion; repelK and restLength do nothing.
var _lin_log: bool = PhysicsFields.ships_on("linLogMode")
var _scaling_ratio: float = PhysicsFields.default_of("scalingRatio")
# Not known until the server has said it: Spread moves it from the stored number.
var _center_gravity_k: float = NAN
var _spread_trail: Array = []
# The Motion dial's numbers, not known until the server has said them.
var _global_speed: float = NAN
var _damping: float = NAN
var _temperature: float = NAN
var _motion_trail: Array = []
const MOTION_VARS: Dictionary = {"globalSpeed": "_global_speed", "damping": "_damping", "temperature": "_temperature"}
var _adaptive_speed: bool = PhysicsFields.ships_on("adaptiveSpeed")
var _physics_http: HTTPRequest = null
# One physics write in flight at a time: _physics_http is single-request, so gate
# presses until request_completed and only commit local repelK/restLength on a
# successful dispatch (a dropped ERR_BUSY press must not drift the tracked values).
var _physics_pending: bool = false
var _last_known_nodes: int = -1
# Server physics state label (settling / settled / paused / GPU not reporting / unavailable),
# set by GraphParity from GET /api/graph/settlement. Empty until the first answer.
var _physics_state_text: String = ""
# Runtime visual factors (client-side only, no HTTP).
var _node_size_factor: float = 1.0
var _told_out_of_sight: int = 0     # how many people were there when it was last looked at
# The room size stored on the server for everybody, 0 until it is known or when there is none.
var _server_room_width: float = 0.0
# Hierarchy / view physics state (server-routed via _physics_http, same one-in-flight
# gate as Spread). Seeded to the backend defaults: DAG rank-bias off, 60-unit shell
# spacing, full 3D (axisCompressionZ 1.0). Committed only on a successful PUT dispatch.
var _dag_bias_on: bool = false
var _rest_when_settled: bool = true
var _dag_level_distance: float = PhysicsFields.default_of("dagLevelDistance")
var _z_compression: float = 1.0
var _plane_bias_k := 0.0
var _plane_spacing: float = PhysicsFields.default_of("planeSpacing")
const SPREAD_VARS: Dictionary = {"scalingRatio": "_scaling_ratio", "repelK": "_repel_k",
	"restLength": "_rest_length", "centerGravityK": "_center_gravity_k"}
const Z_COMPRESSION_FLAT: float = 0.3
const Z_COMPRESSION_FULL_3D: float = 1.0
# ADR-141 Phase 1 — constrained-layout engine. Cycling picker over the backend
# LayoutMode enum (serde camelCase); POSTed to /api/layout/mode via the same
# single-in-flight + auth-header path as the physics writes.
# The modes come from the server's table; these are only their names on the button.
const LAYOUT_MODE_LABELS: Dictionary = {
	"forceDirected": "Force", "hierarchical": "Hierarchical", "radial": "Radial",
	"dagLeftRight": "DAG left-right", "typeClustering": "By type", "spectral": "Spectral",
	"temporal": "Temporal", "clustered": "Clustered",
}
var _layout_mode_idx: int = 0
# Physics values staged at PUT-dispatch time, keyed by the script member var name
# → intended value. They are committed (applied to the member vars) ONLY when the
# PUT returns 2xx in _on_physics_completed; a 401/timeout/500 discards them so the
# tracked state (and the HUD it drives) never diverges from the backend.
var _physics_staged: Dictionary = {}
# Operator-readable reason for the LAST failed server write ("" after a success).
# Shown on the Graph-tab status line and flashed in the HUD's bottom strip, so a
# rejected write (the dev-headset 401/403 trap) is visible in-HMD, not just in
# the log.
var _last_write_error: String = ""

# --- Fold-level ladder (Wave 3, Phase 2) ------------------------------------
# Per-view density level: 0 = ∅ (everything), 1 = hide low-signal, 2 = fold
# subclass chains, 3 = community fold. Local view state — NOT server-routed, so
# two viewers of the same session can hold different fold levels (same posture
# as _node_size_factor). Stepped via the HUD [Fold +]/[Fold -]
# buttons; each step GETs /api/graph/fold and applies the plan to the Rust store.
const FOLD_LEVEL_MIN: int = 0
const FOLD_LEVEL_MAX: int = 3
var _fold_level: int = 0
var _fold_http: HTTPRequest = null
# Directed-cycle overlay (GET /api/analytics/cycles). Own request + gate so a cycle
# fetch never blocks or is blocked by the physics write path.
var _cycles_http: HTTPRequest = null
var _cycles_pending: bool = false
var _cycles_count: int = 0
# One fold fetch in flight at a time; the requested level is staged and committed
# to _fold_level only on a 2xx, mirroring the physics one-in-flight discipline.
var _fold_pending: bool = false
var _fold_staged_level: int = 0
var _nodes_drawn := 0
# Last build stamp line shown (see _show_build_stamp).
var _build_stamp_line: String = ""

# HUD pointer (controller-ray → SubViewport) state: whether the SubViewport holds a
# mouse button we pressed, so it is released exactly once.
var _hud_trigger_was_down: bool = false
# Last valid viewport pixel the pointer sat at, so a click held while the ray
# leaves the panel (or the HUD is grabbed) can be released at the right spot
# instead of latching the SubViewport button-down state.
var _hud_last_px: Vector2 = Vector2.ZERO
# The controller whose aim ray is currently on the HUD panel (else null). Set each
# frame by _update_hud_pointer and read by _update_interaction to suppress node-grab
# engagement for that controller — a trigger pull aimed at the HUD is a button click,
# not a node grab.
var _hud_pointer_controller: XRController3D = null
# QuadMesh_hud size (HUD.tscn HudPanel) — the ray→UV mapping needs the panel extent.
const HUD_QUAD_W: float = 1.4
# HUD.tscn QuadMesh_hud height. 0.875 gives aspect 1.6, matching the 1280×800
# SubViewport exactly so the ray→UV mapping below is undistorted (task #20 redesign;
# was 0.9 against a 1024×640 viewport — a latent aspect mismatch).
const HUD_QUAD_H: float = 0.875
const NODE_SIZE_FACTOR_MIN: float = 0.3
const NODE_SIZE_FACTOR_MAX: float = 3.0
# Radial node context menu (flagship visual query builder). Shared node menu:
# the A/X face button opens it on the wand-targeted node; its items combine the
# query-builder "Mark as ?vN / Clear variable" actions with future Wave-2 expand
# items. Instanced at runtime from RadialMenu.tscn so the scene file stays as-is.
const RADIAL_SCENE_PATH := "res://scenes/RadialMenu.tscn"
const RADIAL_QUAD: float = 0.6              # MenuPanel QuadMesh size (RadialMenu.tscn)
## Radial→mark chain instrumentation (retained, silenced). Flip true to trace the
## whole wand-click → item_selected → mark path in the HP log when diagnosing the
## marking flow; RadialMenu mirrors this via set_debug().
const QB_DEBUG: bool = false
var _radial: Node3D = null
const QueryBuilderScript := preload("res://scripts/query_builder.gd")
var _query := QueryBuilderScript.new()
const NodeMenu := preload("res://scripts/node_menu.gd")
var _node_menu := NodeMenu.new()
const BackHistory := preload("res://scripts/back_history.gd")
var _history := BackHistory.new()
var _back_says: String = ""      # what the button's hint names
const FIND_ROWS := preload("res://scripts/hud_find_pages.gd").NAMES_AT_ONCE
const NO_GRAPH := "No graph has arrived yet."
var _graph_here: bool = false     # a topology has come over the present connection
var _node_notice: String = ""     # the last notice that named a node
var _find_last: String = ""       # what the Find place shows: "find_top" or "find_name:<text>"
var _find_due: float = -1.0       # seconds until it is asked again of a graph still arriving
var _found: Dictionary = {}       # node id → what same_node() needs, for each row there
var _query_refs: Dictionary = {}  # likewise for the marked nodes
var _document_node: Dictionary = {}  # likewise for the page that is open
var _radial_ax_was_down: bool = false       # A/X edge-detect (open/close toggle)
var _radial_pointer_controller: XRController3D = null  # controller aiming at the menu
var _radial_trigger_was_down: bool = false  # menu-click edge-detect for a clean release
var _radial_last_px: Vector2 = Vector2.ZERO

# Live count preview (Phase C). A debounced countOnly POST to
# /api/graph/query/pattern on every pattern change; mirrors the fold work's
# staged-request discipline (single in-flight superseded by cancel_request, finite
# timeout, staged commit on 2xx). -1 count = unknown/pending.
const QUERY_DEBOUNCE_SEC: float = 0.4
const QUERY_PREVIEW_LIMIT: int = 24
var _query_http: HTTPRequest = null
var _query_dirty: bool = false
var _query_debounce: float = 0.0
var _query_count: int = -1
var _query_truncated: bool = false
var _query_pending: bool = false
# Monotonic pattern revision: bumped on every pattern change, captured at POST
# time, and compared on completion so a stale in-flight count can't overwrite a
# newer pattern's result.
var _query_revision: int = 0
var _query_sent_revision: int = -1
# Per-frame pointer arbitration: a controller whose ray is nearer the radial menu
# owns the radial (and yields the HUD); nearer the HUD owns the HUD. One trigger
# pull can therefore never drive both overlapping panels.
var _hud_owner: XRController3D = null
var _radial_owner: XRController3D = null

# Semantic planes (Phase D). Execute POSTs the full pattern; each binding spawns a
# result subgraph on a +Y-stacked plane via PlaneManager. Separate HTTPRequest so a
# heavy execute never blocks the debounced count preview.
const PLANE_LIMIT: int = 24
const PLANE_GAP_M: float = 0.5   # target world-metre gap between layers (pre-fit-scaled)
const PlaneManagerScript := preload("res://scripts/plane_manager.gd")
# WP1/WP2/WP4 desktop-parity wiring (domain colour, settings/filter sync, hulls).
const GraphParityScript := preload("res://scripts/graph_parity.gd")
var _parity: Node = null
## Memory search from the HUD Query page (POST /api/memory-cloud/query, the
## route through its sampled top hits). Created with the memory cloud.
const MemorySearchScript := preload("res://scripts/memory_search.gd")
var _memory_search: Node = null
# Node-mesh LOD (PRD-008 triangle budget): far-tier impostor MultiMesh.
const NodeLod := preload("res://scripts/node_lod.gd")
# ADR-2188: overview sizing/fade maths and the dropped-edge readout, the label
# budget, and the highlight-mask writer (pointer and query state → Rust mask).
const OverviewLod := preload("res://scripts/overview_lod.gd")
const LabelBudget := preload("res://scripts/label_budget.gd")
const TextBatch := preload("res://scripts/text_batch.gd")
const CrowdView := preload("res://scripts/crowd_view.gd")
const BadgeRoom := preload("res://scripts/badge_room.gd")
const HighlightWriter := preload("res://scripts/highlight_writer.gd")
var _hl_writer: RefCounted = HighlightWriter.new()
# Dropped-edge readout last pushed to the HUD (drawn, total), so it updates on change only.
var _edge_readout_drawn: int = -1
var _edge_readout_total: int = -1
# Eye-buffer pixels per radian last pushed to the overview shaders.
var _px_per_rad: float = 0.0
var _px_per_rad_accum: float = 1.0
const PX_PER_RAD_SEC: float = 1.0
# ADR-2189 headset view preferences (Show › Labels & size, Settings › Comfort), persisted
# in xr_prefs.cfg and applied in _apply_view_prefs.
var _label_budget: int = LabelBudget.DEFAULT_BUDGET
var _label_text_scale: float = 1.0
var _dwell_ms: int = 600
var _haptics_on: bool = true
# The arrangement's transform before any two-hand turn or scale (Fit restores it).
var _arrangement_home: Transform3D = Transform3D.IDENTITY
var _edge_budget: int = OverviewLod.EDGE_DEFAULT
var _quality_enabled := false
var _quality_threshold: float = BackendConnection.DEFAULT_QUALITY
const QUALITY_STEP := 0.05
var _hide_filtered := false
var _impostors: MultiMeshInstance3D = null
var _ribbons: MultiMeshInstance3D = null       # far-tier edge ribbons (edge LOD)
# One FrameBudget pass (xr-cloud's frame_budget.rs) shared by the graph's near
# tiers, hulls, memory cloud and route; caps applied each frame below.
const FrameBudgetPass := preload("res://scripts/frame_budget_pass.gd")
var _budget = FrameBudgetPass.new()
# Live memory cloud + relayed query route (XR WP6/WP7, ADR-2133): all of it in
# scripts/memory_cloud_layer.gd; the scene only wires it.
const MemoryCloudLayerScript := preload("res://scripts/memory_cloud_layer.gd")
var _memory_cloud = null  # MemoryCloudLayerScript instance (under GraphRoot)
var _planes = null  # PlaneManagerScript instance
var _exec_http: HTTPRequest = null
var _exec_pending: bool = false

# Wave 2, Feature 1 — predicate expansion in the node radial. When the radial opens
# on a node we GET its relations and repopulate the ring with "→ label (N)" /
# "← label (N)" items (action grammar "expand:<direction>:<edgeType>"). Selecting
# one POSTs /expand and additively merges the returned edges (no re-fit).
const EXPAND_LIMIT: int = 25
var _relations_http: HTTPRequest = null
var _expand_http: HTTPRequest = null
var _radial_node_id: int = -1              # node the radial is currently open on
var _radial_vol: StringName = OVERLAY_VOLUME  # and the volume that node was picked in
var _relations_cache: Dictionary = {}      # node_id -> Array[extra_item dict]

# Wave 2, Feature 2 — search-and-teleport. A menu-button press on empty space opens
# a "top labels" radial (top centrality); selecting glides the XROrigin so the node
# sits TELEPORT_FRONT_M in front of the user, then pulse-highlights it.
const TOP_LABELS_COUNT: int = 12
const TELEPORT_FRONT_M: float = 1.0
const TELEPORT_GLIDE_SEC: float = 0.5
const TELEPORT_PULSE_SEC: float = 1.2
var _teleport_active: bool = false
var _teleport_from: Transform3D = Transform3D.IDENTITY
var _teleport_to: Transform3D = Transform3D.IDENTITY
var _teleport_t: float = 0.0
var _teleport_pulse_id: int = -1
var _teleport_pulse_t: float = 0.0
var _teleport_pulse_applied: bool = false

@onready var graph_root: Node3D = $GraphRoot
@onready var nodes_multi: MultiMeshInstance3D = $GraphRoot/NodesMulti
# Transparent twin of NodesMulti (gem_faded.tres): the nodes whose proximity/grab
# label is showing within arm's length are packed here by Rust at 30 % alpha so
# labels behind the sphere read through it. Optional — the scene works without it (no fade).
@onready var nodes_faded_multi: MultiMeshInstance3D = get_node_or_null("GraphRoot/NodesFadedMulti")
@onready var edges_multi: MultiMeshInstance3D = $GraphRoot/EdgesMulti
# Node halo as camera-facing quads (replaces gem.tres's sphere next_pass).
@onready var nodes_halo_multi: MultiMeshInstance3D = get_node_or_null("GraphRoot/NodesHaloMulti")
# Work-beam layer (ADR-140, Pillar 2 / P3): the reserved AgentMulti MultiMesh, now
# carrying one cylinder per active agent→target-node beam (agent_beam material).
@onready var agent_multi: MultiMeshInstance3D = $GraphRoot/AgentMulti
# Embodiments live under unit-scale roots, never under GraphRoot: an avatar must
# keep its physical size while the graph is fitted/zoomed (the old GraphRoot
# parenting shrank the 0.15 m orb to ~5 mm). PeersRoot is the room frame that people in
# the same room share (docs/XR-client.md), so it is never moved, turned or scaled.
@onready var peers_root: Node3D = $PeersRoot
@onready var avatar_spawner: Node3D = $PeersRoot/AvatarSpawner
@onready var agents_root: Node3D = $AgentsRoot
@onready var agent_spawner: Node3D = $AgentsRoot/AgentSpawner
@onready var agent_effects_root: Node3D = $AgentEffectsRoot
@onready var left_controller: XRController3D = $XROrigin3D/LeftController
@onready var right_controller: XRController3D = $XROrigin3D/RightController
@onready var hud: Node3D = get_node_or_null("XROrigin3D/XRCamera3D/HUD")

signal node_targeted_in_scene(node_id: int)
signal avatar_count_changed(count: int)
signal connection_status_changed(connected: bool)


# On a machine whose cores come in groups with a cache each, a move to another group makes the
# next steps several times dearer, and a busy machine moves this thread often: dropped frames
# with the graph at rest (docs/XR-client.md, CPU gate). Does nothing where there is one group.
func _stay_near_the_cache() -> void:
	if _binary_client == null or not _binary_client.has_method("pin_thread_to_l3"):
		return
	_own_cpus = _binary_client.pin_thread_to_l3()
	print("GraphScene: main thread %s" % (("kept on CPUs %s" % str(_own_cpus)) if not _own_cpus.is_empty() else "may run on any CPU"))


func _load_trial_phrases() -> void:
	var path := OS.get_environment("XR_ONTOLOGY_PHRASES")
	if path.is_empty():
		return
	var file := FileAccess.open(path, FileAccess.READ)
	if file == null:
		push_warning("Ontology phrase snapshot unavailable")
		return
	var parsed: Variant = JSON.parse_string(file.get_as_text())
	if parsed is not Dictionary:
		push_warning("Invalid ontology phrase snapshot")
		return
	_phrase_by_page = parsed
	print("GraphScene: %d ontology phrase suggestions" % _phrase_by_page.size())


func _trial_phrase(vid: StringName, label: String) -> String:
	if vid != &"ontology" or _phrase_by_page.is_empty():
		return ""
	var phrase: Variant = _phrase_by_page.get(_slugify(label), "")
	return phrase if phrase is String else ""


func _ready() -> void:
	_load_trial_phrases()
	# The flat fallback camera is only for non-XR (desktop diagnostic / no-HMD
	# fallback). In an XR session the XRCamera3D must drive both eyes, so release
	# the flat camera's `current` flag to avoid it stealing the viewport.
	var flat_cam: Camera3D = get_node_or_null("FlatFallbackCamera")
	if flat_cam != null:
		# XR session drives both eyes via XRCamera3D — the flat camera must NOT be
		# current or it steals the viewport and the HMD layer goes empty (SteamVR
		# falls back to its home environment). Only make it current for a non-XR
		# desktop/diagnostic run.
		flat_cam.current = not get_viewport().use_xr
	# Godot 4.8: a use_xr viewport whose current camera is not an XRCamera3D logs
	# "current camera is not an XRCamera3D" and a GLES3 view-count mismatch at the
	# XRBoot→GraphScene switch. The scene file makes XRCamera3D current from the
	# moment it enters the tree; this keeps it so if anything above changed it.
	var xr_cam: XRCamera3D = get_node_or_null("XROrigin3D/XRCamera3D") as XRCamera3D
	if xr_cam != null and get_viewport().use_xr:
		xr_cam.current = true
	# Detach the HUD from the camera so it stops following the gaze; re-anchor it
	# in the play space as a world-fixed panel the user can grab and reposition
	# with a wand (see _update_hud_grab). Deferred so we don't reparent while the
	# XR node tree is still being built.
	if hud != null:
		_reparent_hud_to_world.call_deferred()
	NetTrust.restore()
	# gdext classes are #[class(no_init)] in Rust — construct via their static create() factory, not ClassDB.instantiate() (which cannot build a no_init class).
	_build_connections()
	_stay_near_the_cache()
	_presence_client = PresenceClientNode.create()
	_interaction = XrInteraction.create()
	_lod_policy = LodPolicy.create()
	_voice_router = SpatialVoiceRouter.create()
	_proxemics = ProxemicsSolver.create()
	_selection = SelectionArbiterNode.create()
	_gaze_tracker = GazeTracker.create()
	# One signing identity for both the graph socket and the intervention POST. Without a key
	# that can be read there is none, and nothing is signed.
	var _nostr_secret := HeadsetConfig.nostr_secret()
	_nostr_secret_present = not _nostr_secret.is_empty()
	_nostr_auth = NostrAuth.create(_nostr_secret)
	_say_if_keyless()

	if _selection != null and _selection.has_signal("selection_made"):
		_selection.connect("selection_made", Callable(self, "_on_selection_made"))

	if _binary_client != null:
		# Positions, colours and centrality live in the Rust render store: no signal
		# per node, and no copy in GDScript.
		_binary_client.connect("topology_updated", Callable(self, "_on_topology_updated"))
		if _binary_client.has_signal("text_message"):
			_binary_client.connect("text_message", Callable(self, "_on_graph_text"))
	if _presence_client != null:
		_presence_client.connect("avatar_joined", Callable(self, "_on_avatar_joined"))
		_presence_client.connect("avatar_left", Callable(self, "_on_avatar_left"))
		_presence_client.connect("roster_reset", Callable(self, "_clear_avatars"))
		# An older library does not say when the list is complete; then everybody starts where they are.
		if _presence_client.has_signal("roster_complete"):
			_presence_client.connect("roster_complete", Callable(self, "_on_roster_complete"))
		_presence_client.connect("avatar_pose_updated", Callable(self, "_on_avatar_pose_updated"))
		if _presence_client.has_signal("participants_changed"):
			_presence_client.connect("participants_changed", _on_participants_changed)
		if _presence_client.has_signal("connection_changed"):
			_presence_client.connect("connection_changed", Callable(self, "_on_presence_connection_changed"))
		if _presence_client.has_signal("connection_failed"):
			_presence_client.connect("connection_failed", _on_presence_failed)
		if _presence_client.has_signal("presence_kicked"):
			_presence_client.connect("presence_kicked", Callable(self, "_on_presence_kicked"))
	if _interaction != null:
		_interaction.connect("node_targeted", Callable(self, "_on_node_targeted"))
		_interaction.connect("node_grabbed", Callable(self, "_on_node_grabbed"))

	# Instance the shared radial node menu (visual query builder + future expand).
	var radial_scene: PackedScene = load(RADIAL_SCENE_PATH)
	if radial_scene != null:
		_node_menu.setup(self)
		_radial = radial_scene.instantiate()
		add_child(_radial)
		if _radial.has_signal("item_selected"):
			_radial.item_selected.connect(_on_radial_item_selected)
		if _radial.has_method("set_debug"):
			_radial.set_debug(QB_DEBUG)

	# Dedicated request for the live query-count preview (separate gate from the
	# fold/physics/observe requests so none can block the others).
	_query_http = HTTPRequest.new()
	add_child(_query_http)
	_query_http.request_completed.connect(_on_query_count_completed)
	_query_http.timeout = 10.0

	# Wave 2, Feature 1 — node-radial predicate expansion. Two dedicated requests so
	# neither the relations fetch nor the expand POST can block the query/fold gates.
	_relations_http = HTTPRequest.new()
	add_child(_relations_http)
	_relations_http.request_completed.connect(_on_relations_completed)
	_relations_http.timeout = 8.0
	_expand_http = HTTPRequest.new()
	add_child(_expand_http)
	_expand_http.request_completed.connect(_on_expand_completed)
	_expand_http.timeout = 12.0

	# Execute request + the semantic-plane manager (parented under GraphRoot so plane
	# +Y offsets ride the same fit transform as the graph).
	_exec_http = HTTPRequest.new()
	add_child(_exec_http)
	_exec_http.request_completed.connect(_on_execute_completed)
	_exec_http.timeout = 15.0
	_planes = PlaneManagerScript.new()
	_planes.name = "SemanticPlanes"
	if graph_root != null:
		graph_root.add_child(_planes)
		var node_mesh: Mesh = nodes_multi.multimesh.mesh if nodes_multi != null and nodes_multi.multimesh != null else null
		var edge_mesh: Mesh = edges_multi.multimesh.mesh if edges_multi != null and edges_multi.multimesh != null else null
		var node_mat: Material = nodes_multi.material_override if nodes_multi != null else null
		var edge_mat: Material = edges_multi.material_override if edges_multi != null else null
		_planes.configure(_binary_client, node_mesh, edge_mesh, node_mat, edge_mat)
	_memory_cloud = MemoryCloudLayerScript.new()
	_memory_cloud.name = "MemoryCloud"
	_cloud_root = Node3D.new()
	_cloud_root.name = "MemoryCloudRoot"
	add_child(_cloud_root)
	if graph_root != null:
		_cloud_root.add_child(_memory_cloud)
		_memory_cloud.configure(_http_base(), Callable(self, "_auth_headers"))
		_memory_cloud.pointer = right_controller
		# frame the cloud on the graph (desktop cloudFrame.ts): robust bounds of every
		# node, with the always-separated layout folded out (ADR-2135)
		if _binary_client != null and _binary_client.has_method("graph_robust_bounds"):
			var client: RefCounted = _binary_client
			_memory_cloud.graph_bounds_source = func() -> PackedFloat32Array:
				return client.graph_robust_bounds()
		_memory_cloud.status_changed.connect(func(_s: String, _d: String) -> void: _refresh_memory_cloud_hud())
		_memory_cloud.route_changed.connect(func(shown: bool, _hops: int) -> void: _text_batch.set_route_shown(shown))
		_memory_cloud.route_stats_changed.connect(func(line: String) -> void:
			if hud != null and hud.has_method("set_memory_route_line"):
				hud.set_memory_route_line(line))
		_memory_search = MemorySearchScript.new()
		_memory_search.name = "MemorySearch"
		add_child(_memory_search)
		_memory_search.setup(_http_base(), Callable(self, "_auth_headers"), _memory_cloud, hud)
	if hud != null:
		if hud.has_signal("query_execute_pressed"):
			hud.query_execute_pressed.connect(_execute_query)
		if hud.has_signal("query_clear_pressed"):
			hud.query_clear_pressed.connect(_clear_query)

	# HTTPRequest for the M4-RAY liveness observe POST (created at runtime so the
	# scene file stays script-only; the request is async and non-blocking).
	_observe_http = HTTPRequest.new()
	add_child(_observe_http)

	# Dedicated request for the HUD physics controls (separate from the observe
	# POST and the HUD decide POST so none of them can block the others).
	_physics_http = HTTPRequest.new()
	add_child(_physics_http)
	# Bound + gated: request_completed reopens the in-flight gate; a finite timeout
	# guarantees it fires even on a stalled connection so the gate never latches.
	_physics_http.request_completed.connect(_on_physics_completed)
	_physics_http.timeout = 10.0

	# Dedicated request for the shared agents demo POST (ADR-2142): its own gate, so the demo
	# button can never block, or be blocked by, the physics writes.
	_demo_http = HTTPRequest.new()
	add_child(_demo_http)
	_demo_http.request_completed.connect(_on_demo_completed)
	_demo_http.timeout = 10.0

	# Dedicated request for the fold-ladder GET (own gate, so a fold fetch never
	# blocks or is blocked by the physics PUT path).
	_fold_http = HTTPRequest.new()
	add_child(_fold_http)
	_fold_http.request_completed.connect(_on_fold_completed)
	_fold_http.timeout = 10.0

	_cycles_http = HTTPRequest.new()
	add_child(_cycles_http)
	_cycles_http.request_completed.connect(_on_cycles_completed)
	_cycles_http.timeout = 10.0

	_init_label_pool()
	_apply_view_prefs()
	_probe_eye_gaze()
	_wire_hud()
	_parity = GraphParityScript.new()
	_parity.name = "GraphParity"
	add_child(_parity)
	if _binary_client != null and _nostr_auth != null and _binary_client.has_method("set_own_pubkey") and _nostr_auth.has_method("pubkey_hex"):
		_binary_client.set_own_pubkey(str(_nostr_auth.pubkey_hex()))
	_parity.setup(self, _binary_client, graph_root, hud)
	_parity.apply_backend_palette("visionclaw")
	_restore_colour_mode()
	if graph_root != null:
		# Template only now: the volumes' sources copy its mesh and material.
		_impostors = NodeLod.make_impostor_instance()
		graph_root.add_child(_impostors)
		_ribbons = NodeLod.make_ribbon_instance()
		graph_root.add_child(_ribbons)
	_build_volumes()
	_build_link_layer()
	_start_native_shim()
	_ensure_beat()
	_voice = VoiceControl.new()
	_voice.name = "VoiceControl"
	add_child(_voice)
	_voice.setup(self, hud)
	_set_muted(XrPrefs.starts_muted())
	if XrPrefs.mute_is_a_guess():
		# Written down, or the next setting saved would leave a sound file that says nothing of it.
		XrPrefs.set_flag(XrPrefs.KEY_MIC_MUTED, true)
		var why := "This headset's settings could not be read.\nThe microphone starts muted: press Unmute on the panel."
		_say_in_view(why)
		if hud != null:
			hud.flash_notice(why.replace("\n", " "), HUD_CUE_SEC)
	_build_hands()
	_tune_standalone()
	_build_room()
	CandidateMark.attach(self, hud.candidates.client)
	hud.candidates.client.changed.connect(_tell_open_question)
	_guide = ConnectionGuide.new()
	_guide.name = "ConnectionGuide"
	add_child(_guide)
	_guide.setup(self, hud)
	_guide.trust_requests()
	if _guide.has_server():
		_connect_from_env()
	else:
		_guide.ask_first_address()


# One BackendConnection per content source (ADR-2159): each owns its client,
# caps, reconnect backoff, pins and generation. `_binary_client` is the
# VisionClaw connection's client for the VisionClaw-only features.
func _build_connections() -> void:
	var secret: String = HeadsetConfig.nostr_secret()
	_vc_conn = BackendConnection.make(&"visionclaw", "visionclaw", _vc_base(), secret)
	_cs_conn = BackendConnection.make(&"codescape", "codescape", _cs_base(), "")
	for conn: Node in [_vc_conn, _cs_conn]:
		add_child(conn)
		_conns[conn.conn_id] = conn
		conn.connected_changed.connect(_on_conn_connected_changed)
		conn.topology_changed.connect(_on_conn_topology_changed)
		conn.refused.connect(_on_conn_refused)
	_binary_client = _vc_conn.client


# The E3 arrangement (§7.2): three emulated volumes on the §1 ring, each fed by
# a ConnectionVolumeSource for its (connection, class mask) binding. The source
# copies the scene's own MultiMesh meshes and materials, so nodes and edges look
# as they always have.
func _build_volumes() -> void:
	_arrangement = VolumeArrangementScript.new()
	_arrangement.name = "VolumeArrangement"
	add_child(_arrangement)
	_arrangement_home = _arrangement.transform
	var templates := {
		"nodes": nodes_multi, "faded": nodes_faded_multi, "halos": nodes_halo_multi,
		"impostors": _impostors, "edges": edges_multi, "ribbons": _ribbons,
	}
	for vid: StringName in VOLUME_ORDER:
		var b: Dictionary = VOLUME_BINDINGS[vid]
		var v: Node3D = EmulatedVolumeScene.instantiate()
		v.name = "Volume_%s" % vid
		v.volume_id = vid
		_arrangement.add_volume(v, float(b["yaw"]))
		var conn: Node = _conns.get(b["conn"], null)
		var src = ConnectionVolumeSource.new(conn, int(b["mask"]))
		src.edge_budget = _edge_budget
		src.set_templates(templates)
		v.attach(src)
		_volumes[vid] = v
		_sources[vid] = src
		var label := Label3D.new()
		label.name = "OfflineLabel"
		label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
		label.pixel_size = 0.002
		label.font_size = 48
		label.outline_size = 8
		label.modulate = Color(1.0, 0.75, 0.45)
		label.text = "%s offline" % str(b["name"])
		v.add_child(label)
		_offline_labels[vid] = label
		v.set_focused(vid == _focused_volume)
	# The old single-graph MultiMeshes under GraphRoot are templates now; keep them
	# empty so nothing is drawn twice.
	for mmi: MultiMeshInstance3D in [nodes_multi, nodes_faded_multi, nodes_halo_multi, edges_multi, _impostors, _ribbons]:
		if mmi != null and mmi.multimesh != null:
			mmi.multimesh.instance_count = 0
			mmi.visible = false
	_update_offline_labels()
	_build_splat_volume()
	_build_portals()


# ADR-2170: a Gaussian splat scene is a fourth volume in the arrangement, off by default
# (`XrPrefs.splat_scene()`). It is deliberately not in VOLUME_BINDINGS, VOLUME_ORDER or
# `_volumes`: it has no graph connection, so none of the graph's per-volume packing,
# picking, labels, links or physics reach it. The arrangement and SpacePortals handle
# it as they do any volume (ring slot, enter, portal, leave).
func _build_splat_volume() -> void:
	if not XrPrefs.splat_scene() or _arrangement == null or _splat != null:
		_sync_hud_splat()
		return
	_splat = SplatVolumeScript.new()
	_splat.name = "Volume_splat"
	_arrangement.add_volume(_splat, SplatVolumeScript.RING_YAW)
	_splat.configure(_vc_conn, Callable(self, "_auth_headers"))
	_splat.bind_budget(_budget)
	_splat.reduced_motion = _reduced_motion
	_splat.credits_changed.connect(func(_line: String) -> void: _sync_hud_splat())
	_splat.loaded.connect(func(_tier: int, _n: int) -> void: _sync_hud_splat())
	_splat.load_failed.connect(func(_reason: String, _refused: bool) -> void: _sync_hud_splat())
	_splat.request_asset("")
	_sync_hud_splat()


# HUD "Splat" toggle: the first press builds the volume (and stores the choice, which
# outranks XR_SPLATS from then on); later presses show or hide it like the graph
# volumes. Hiding while inside the scene leaves it first; showing a failed scene retries.
func toggle_splat_scene() -> void:
	if _splat == null:
		XrPrefs.set_splat_scene(true)
		_build_splat_volume()
		return
	var on: bool = not bool(_splat.visible_state)
	if not on and _splat.is_entered():
		leave_volume_space()
	_splat.request_visible(on)
	XrPrefs.set_splat_scene(on)
	if on and _splat.phase == SplatVolumeScript.Phase.FAILED:
		_splat.request_asset("")
	_sync_hud_splat()


# The credits line and the Layout page's Enter button follow the splat volume.
func _sync_hud_splat() -> void:
	if hud == null:
		return
	if hud.has_method("set_splat_state"):
		hud.set_splat_state(_splat_hud_state())
	if _splat == null:
		return
	if hud.has_method("set_credits"):
		hud.set_credits(_splat.credits_line())


# {enabled, available, entered, loading, failure} for the HUD's Splat toggle and the
# Layout page's Splat Scene group. Enabled = built and shown.
func _splat_hud_state() -> Dictionary:
	if _splat == null:
		return {"enabled": false}
	var ph: int = _splat.phase
	var failed: bool = ph == SplatVolumeScript.Phase.FAILED
	var merged: bool = _portals != null and _portals.is_merged()
	return {
		"enabled": bool(_splat.visible_state),
		"available": _splat.loaded_tier > 0,
		"entered": _splat.is_entered() and not merged,
		"stageable": not _splat.stage().is_empty() and _volumes.has(MERGED_GUEST),
		"merged": merged,
		"scale_mult": _portals.merged_scale() if merged else XrPrefs.merged_splat_scale(),
		"metres_per_unit": _portals.viewer_scale() if merged else 0.0,
		"loading": not failed and _splat.loaded_tier <= 0,
		"failure": str(_splat.failure) if failed else "",
	}


# Once per frame after the volumes' fit: the splat volume fits like any volume, then
# states its demand and draws within the grant (before the budget pass runs).
func _tick_splat(delta: float) -> void:
	if _splat == null:
		return
	if _splat.visible_state and not _splat.is_closed:
		_splat.tick(delta)
	_splat.update_splat(delta)


# ADR-2166: the opt-in "entered" state over the ring. Native container arm,
# offline and reduced-motion state are read live through callables.
func _build_portals() -> void:
	_portals = SpacePortalsScript.new()
	_portals.name = "SpacePortals"
	_portals.bind(_arrangement)
	_portals.native_check = _native_arm_owns_layout
	_portals.offline_check = _volume_offline
	_portals.reduced_motion = _reduced_motion
	_portals.room_width = _room_width()
	_portals.walkthrough_enabled = XrPrefs.portal_walkthrough()
	_portals.entered_changed.connect(_on_portal_entered_changed)
	_portals.attach_fade(_portal_camera())


# The scene's own XRCamera3D (the dim quad rides on it); the viewport lookup
# is the fallback when the node path is not there.
func _portal_camera() -> XRCamera3D:
	var cam := get_node_or_null("XROrigin3D/XRCamera3D") as XRCamera3D
	return cam if cam != null else _find_xr_camera()


# True while the native container owns the arrangement fit, or it has been
# chosen and not yet started: Enter is refused in both.
func _native_arm_owns_layout() -> bool:
	return _shim_pending_start or (_shim != null and _shim.is_native())


func _volume_offline(vid: StringName) -> bool:
	# The splat volume has no graph connection: it can be entered once a scene is loaded.
	if vid == SplatVolumeScript.VOLUME_ID:
		return _splat == null or _splat.loaded_tier <= 0
	var conn: Node = _conn_for_volume(vid)
	return conn == null or not conn.is_connected_now()


# Budget hook (stream XE): favour the entered space in the near-cap split. The
# method is guarded so this works before and after FrameBudgetPass has it.
func _on_portal_entered_changed(_entered_id: StringName) -> void:
	_end_two_hand()  # what the grips held is not what is there next
	# Entering, swapping or leaving a space snaps every volume's Content transform
	# (and turns a held volume into a portal): no node stays held through it.
	_release_grab()
	if _budget != null and _budget.has_method("set_volume_weights"):
		_budget.set_volume_weights(_portals.budget_weights())
	_sync_hud_backend()
	_sync_hud_splat()
	_sync_back()


## Enters volume `vid` (or swaps to it). False and no change when refused.
func enter_volume_space(vid: StringName) -> bool:
	if _portals == null:
		return false
	_end_box_grip()
	_portals.walkthrough_enabled = XrPrefs.portal_walkthrough()
	var cam: XRCamera3D = _portal_camera()
	_portals.attach_fade(cam)  # no-op once attached
	var pos := Vector3.ZERO if cam == null else cam.global_position
	var heading := Vector3(0.0, 0.0, -1.0) if cam == null else -cam.global_transform.basis.z
	# The floor is the XR origin's height (locomotion can fly it off zero).
	var origin: XROrigin3D = _find_xr_origin()
	var floor_y := 0.0 if origin == null else origin.global_position.y
	var from: StringName = _space_now()
	if not _portals.enter(vid, pos, heading, floor_y):
		return false
	_history.push("entering %s" % str(VOLUME_BINDINGS.get(vid, {}).get("name", "the scanned scene")), from)
	_sync_back()
	return true


func leave_volume_space() -> bool:
	return _portals != null and _portals.leave()


# ADR-2178: the merged splat space joins the splat stage and the ontology volume.
const MERGED_GUEST := &"ontology"


## Toggles the merged splat space: the staged splat scene at viewer scale with the
## ontology volume hanging between the start and the scene's focus. Leaves it when it
## is on. False and no change when the scene has no stage or the request is refused.
func toggle_merged_splat_space() -> bool:
	if _portals == null or _splat == null:
		return false
	if _portals.is_merged():
		return _portals.leave()
	_end_box_grip()
	var cam: XRCamera3D = _portal_camera()
	_portals.attach_fade(cam)
	var pos := Vector3.ZERO if cam == null else cam.global_position
	var heading := Vector3(0.0, 0.0, -1.0) if cam == null else -cam.global_transform.basis.z
	var origin: XROrigin3D = _find_xr_origin()
	var floor_y := 0.0 if origin == null else origin.global_position.y
	if not _portals.enter_merged(SplatVolumeScript.VOLUME_ID, MERGED_GUEST, _splat.stage(),
			XrPrefs.merged_splat_scale(), pos, heading, floor_y):
		return false
	_history.push("entering the scanned scene", &"")
	_sync_back()
	return true


# --- Back ---------------------------------------------------------------------------

func _space_now() -> StringName:
	return _portals.entered_id() if _portals != null else &""


# The wearer was moved by `what`, from where the rig was at `from`.
func _remember_move(what: String, from: Transform3D, node: Dictionary = {}) -> void:
	_history.push(what, _space_now(), func() -> void:
		_teleport_active = false  # a glide under way would put the rig elsewhere
		($XROrigin3D as Node3D).transform = from, Callable(), node)
	_sync_back()


# --- names that must not outlive their node ------------------------------------------

# A node as something that keeps it for later must know it: its number belongs to one topology.
func _node_ref(id: int) -> Dictionary:
	return {"id": id, "label": str(_binary_client.label_of(id)),
			"meta": str(_binary_client.meta_id_of(id)) if _binary_client.has_method("meta_id_of") else ""}


## Whether the graph now shown has the node that `ref` was made of, under the same number.
func same_node(ref: Dictionary) -> bool:
	return _graph_here and not ref.is_empty() and str(ref["label"]) != "" and _node_ref(int(ref["id"])) == ref


# A notice that names a node; it goes with the graph.
func _say_of_node(text: String, seconds: float = 4.0) -> void:
	_node_notice = text
	hud.flash_notice(text, seconds)


# Numbers of the topology that was, which may mean other nodes now.
func _drop_numbers() -> void:
	if _radial != null and _radial.visible:
		_radial.close()
	_radial_node_id = -1
	_relations_cache.clear()
	if _relations_http != null:
		_relations_http.cancel_request()
	for hand: int in 2:
		_dc_last_id[hand] = -1
	if hud != null and _node_notice != "" and hud._notice_text == _node_notice:
		hud.flash_notice("", 0.0)
	_node_notice = ""


# The graph has gone: nothing that names a node of it may be read or pressed.
func _forget_node_names() -> void:
	_graph_here = false
	_drop_numbers()
	_find_again()
	_sync_back()
	_refresh_query_hud()
	_update_proximity_labels()


# A topology has come: what was kept of the one before stays only where the node is the same.
func _keep_known_nodes() -> void:
	_drop_numbers()
	_graph_here = true
	_node_menu.keep_known()
	for ref: Dictionary in _query_refs.values():
		if not same_node(ref):
			_unmark_query_var(ref["id"])
		elif _binary_client.has_method("set_query_var"):
			_binary_client.set_query_var(ref["id"], _query.palette_index(ref["id"]))
	if hud != null and not _document_node.is_empty() and not same_node(_document_node):
		_document_node = {}
		hud.hide_document()
	_sync_back()
	_refresh_query_hud()
	_find_again()


# What a press of Back would undo now; "" for nothing.
func _back_undoes() -> String:
	var e: Dictionary = _history.last(_space_now())
	if same_node(e.get("node", {})):
		return "going to “%s”" % str(e["node"]["label"]).left(40)
	return str(e.get("what", ""))


# Wherever a step is made, or overtaken by hand, so that the button's hint is what a press does.
func _sync_back() -> void:
	_back_says = _back_undoes()
	if hud != null and hud.has_method("set_back"):
		hud.set_back(_back_says, _history.size())


# The button. Should its hint have named another step after all, the press only puts that right.
func _press_back() -> String:
	var says: String = _back_says
	_sync_back()
	if says != _back_says and _back_says != "":
		return "Back now undoes something else: %s. Press again for that." % _back_says
	return go_back()


## Undoes the last jump, Enter or Fit view, always in the dark. "" when it is under way, else why
## it is not.
func go_back() -> String:
	var entered: StringName = _space_now()
	var e: Dictionary = _history.last(entered)
	if e.is_empty():
		_sync_back()
		return "There is nothing to go back to."
	if _any_grab_id() != -1:
		return "Let go of the node first."
	var put_back := func() -> void:
		_release_grab()
		if (e["undo"] as Callable).is_valid():
			e["undo"].call()
	if _portals == null:
		put_back.call()
	elif not (_portals.leave(put_back) if entered != e["entered"] else _portals.change_in_dark(put_back)):
		return "Wait until the view has changed."
	_history.pop()
	_sync_back()
	return ""


## Steps the merged space's viewer scale (`dir` −1 smaller, +1 larger) about where the
## user stands, and remembers the multiplier.
func step_merged_splat_scale(dir: int) -> bool:
	if _portals == null or not _portals.is_merged():
		return false
	_release_grab()
	var cam: XRCamera3D = _portal_camera()
	var head := Vector3.ZERO if cam == null else cam.global_position
	var mult: float = SpacePortalsScript.step_scale(_portals.merged_scale(), dir)
	if not _portals.set_merged_scale(mult, head):
		return false
	XrPrefs.set_merged_splat_scale(mult)
	_sync_hud_splat()
	return true


func _merged_guest() -> StringName:
	return _portals.merged_guest() if _portals != null else &""


func _tick_portals(delta: float) -> void:
	if _portals == null:
		return
	_portals.tick(delta)
	var cam: XRCamera3D = _find_xr_camera()
	if cam != null and _portals.walkthrough_enabled:
		# The same floor as a HUD Enter: the XR origin's height, not world zero.
		var origin: XROrigin3D = _find_xr_origin()
		var floor_y := 0.0 if origin == null else origin.global_position.y
		_portals.update_walkthrough(cam.global_position, -cam.global_transform.basis.z, delta, floor_y)


func _update_offline_labels() -> void:
	for vid: StringName in _offline_labels:
		var conn: Node = _conn_for_volume(vid)
		var up: bool = conn != null and conn.is_connected_now()
		_offline_labels[vid].visible = not up


# {volume_id: {shown, online, name}} for the HUD's volume row.
func _volume_states() -> Dictionary:
	var out: Dictionary = {}
	for vid: StringName in VOLUME_ORDER:
		var v: Node3D = _volumes.get(vid, null)
		var conn: Node = _conn_for_volume(vid)
		out[vid] = {
			"shown": v != null and bool(v.visible_state),
			"online": conn != null and conn.is_connected_now(),
			"name": str(VOLUME_BINDINGS[vid]["name"]),
			"entered": _portals != null and _portals.entered_id() == vid,
		}
	return out


# §7.3: decide native vs emulated once at boot and log it. A native decision
# starts only once OpenXR is up (C's note: never from XRBoot); see _physics_process.
func _start_native_shim() -> void:
	_shim = NativeContainerShim.new()
	_shim.name = "NativeContainerShim"
	add_child(_shim)
	var d: Dictionary = _shim.evaluate()
	print("GraphScene: spatial container mode=%s reason=%s" % [d.get("mode", ""), d.get("reason", "")])
	if _shim.has_signal("fallback"):
		_shim.fallback.connect(_on_shim_fallback)
	_shim_pending_start = str(d.get("mode", "")) == "native"
	# A closed native container ends the XR session (C's finding 2). The backend
	# connections are left alone (§4): a session may stop and begin again (headset
	# off/on, runtime dashboard) and the volumes must still be live when it does.
	var xr: XRInterface = XRServer.find_interface("OpenXR")
	if xr != null and xr.has_signal("session_stopping"):
		xr.session_stopping.connect(_on_xr_session_stopping)
	# Headset back on (session begins or regains focus): redial whatever is down
	# without waiting for its grown backoff or a press of Reconnect (audit D2).
	for sig: String in ["session_begun", "session_focussed", "session_visible"]:
		if xr != null and xr.has_signal(sig):
			xr.connect(sig, _resume_connections.bind(sig))


func _openxr_ready() -> bool:
	var xr: XRInterface = XRServer.find_interface("OpenXR")
	return xr != null and xr.is_initialized()


func _on_shim_fallback(reason: String) -> void:
	print("GraphScene: spatial container fell back to emulated (%s)" % reason)
	if OS.is_debug_build() and hud != null and hud.has_method("flash_notice"):
		hud.flash_notice("Spatial container: emulated (%s)" % reason, 4.0)


func _on_xr_session_stopping() -> void:
	print("GraphScene: XR session stopping; backend connections kept")


# App resumed or refocused (Android pause/resume, desktop focus): same as the XR
# session coming back.
func _notification(what: int) -> void:
	if what == NOTIFICATION_APPLICATION_PAUSED:
		_app_paused = true
		_apply_hands_focus()
	elif what == NOTIFICATION_APPLICATION_RESUMED:
		_app_paused = false
		_apply_hands_focus()
		_resume_connections("app_resumed")
	elif what == NOTIFICATION_APPLICATION_FOCUS_IN:
		_resume_connections("app_focus_in")


# Redial every graph connection that is down, now (BackendConnection.resume). A
# connection that is up is left alone; a half-open one is closed by the client's
# read deadline and redialled through its backoff.
func _resume_connections(reason: String) -> void:
	for conn: Node in _conns.values():
		if conn != null and conn.has_method("resume") and conn.resume():
			print("GraphScene: %s; redialling %s" % [reason, conn.conn_id])


# §7.4: each visible volume ticks (its fit re-reads the source extent every
# FIT_RECOMPUTE ticks, B's note); GraphRoot follows the overlay volume's Content
# so the VisionClaw overlays share its frame.
func _tick_volumes(delta: float) -> void:
	if _shim_pending_start and _openxr_ready():
		_shim_pending_start = false
		_shim.start(_arrangement)
	for vid: StringName in _volumes:
		var v: Node3D = _volumes[vid]
		if v.visible_state:
			v.tick(delta)
	var ov: Node3D = _volumes.get(OVERLAY_VOLUME, null)
	if ov != null and graph_root != null and ov.content != null and ov.content.is_inside_tree():
		graph_root.global_transform = ov.content.global_transform
		_graph_scale = maxf(_uniform_scale(graph_root.global_transform), 1.0e-6)
		if agent_multi != null:
			# The margin is in graph units and widens the cull box evenly, so the sort centre stays.
			agent_multi.extra_cull_margin = BEAM_CULL_M / _graph_scale
	_place_cloud_root()


# The memory cloud stays world furniture (ADR-2158 D4): once per VisionClaw
# topology it is framed the way the single graph used to be, in front of the
# user at GRAPH_TARGET_SPAN, and then left alone.
func _place_cloud_root() -> void:
	if _cloud_placed or _cloud_root == null or _binary_client == null:
		return
	if not _binary_client.has_method("graph_robust_bounds"):
		return
	var b: PackedFloat32Array = _binary_client.graph_robust_bounds()
	if b.size() < 4 or b[3] <= 0.001:
		return
	var s: float = GRAPH_TARGET_SPAN / (2.0 * b[3])
	var c := Vector3(b[0], b[1], b[2])
	_cloud_root.transform = Transform3D(Basis.IDENTITY.scaled(Vector3(s, s, s)), GRAPH_ANCHOR - c * s)
	_cloud_placed = true


# §7.4/§7.7: pack each visible, connected volume with its share of the frame
# budget's near caps; a hidden or offline volume draws nothing. The overlay
# volume packs last so its pack slot stays active for the ray, beams and hulls.
func _pack_volumes() -> void:
	var cam: Camera3D = get_viewport().get_camera_3d()
	if cam == null:
		return
	var cam_world: Vector3 = cam.global_position
	var edge_ratio: float = EDGE_WORLD_RADIUS / EDGE_MESH_RADIUS
	var order: Array[StringName] = []
	for vid: StringName in VOLUME_ORDER:
		if vid != OVERLAY_VOLUME:
			order.append(vid)
	order.append(OVERLAY_VOLUME)
	for vid: StringName in order:
		var v: Node3D = _volumes.get(vid, null)
		var src = _sources.get(vid, null)
		if v == null or src == null:
			continue
		var conn: Node = _conn_for_volume(vid)
		if not v.visible_state or conn == null or not conn.is_connected_now():
			src.clear_instances()
			if vid == OVERLAY_VOLUME:
				_empty_overlay_slot(src)
			continue
		var share: Dictionary = _budget.volume_caps.get(vid, {})
		var gem_cap: int = int(share.get("gem_nodes", _budget.caps["gem_nodes"]))
		var cyl_cap: int = int(share.get("cylinder_edges", _budget.caps["cylinder_edges"]))
		src.update_node_radius(v.bounds * _uniform_scale(v.global_transform), _node_size_factor)
		src.pack(cam_world, float(src.node_radius) / NODE_MESH_RADIUS, edge_ratio, gem_cap, cyl_cap, NodeLod.NEAR_RADIUS_M, NodeLod.NEAR_EDGE_RADIUS_M)
		if vid == OVERLAY_VOLUME and agent_multi != null:
			agent_multi.custom_aabb = src.sort_box  # the beams are a layer of that graph
	_update_edge_readout()


## ADR-2188 D2 / ADR-2179 P4: sum what the shown volumes drew against the edges they
## have and show "Edges N of M drawn" in the HUD header whenever any were dropped.
## Integer compares per frame; the HUD is touched only when a count changes.
func _update_edge_readout() -> void:
	var nodes := 0
	var drawn: int = 0
	var total: int = 0
	for vid: StringName in _sources:
		var src = _sources[vid]
		if src == null or not src.has_method("dropped_edges"):
			continue
		var v: Node3D = _volumes.get(vid, null)
		if v == null or not v.visible_state:
			continue
		if src.has_method("drawn_nodes"):
			nodes += int(src.drawn_nodes())
		drawn += int(src.drawn_edges())
		total += int(src.edge_total)
	if _nodes_drawn != nodes:
		_nodes_drawn = nodes
		_refresh_controls_status()
	if drawn == _edge_readout_drawn and total == _edge_readout_total:
		return
	_edge_readout_drawn = drawn
	_edge_readout_total = total
	if hud != null and hud.has_method("set_edge_readout"):
		hud.set_edge_readout(OverviewLod.edge_readout(drawn, total))


## Feed the overview shaders the eye buffer's pixels per radian (ADR-2188 D1/D2):
## the node pixel floor and the ribbon width and length fade are in pixels. Polled
## once a second; the materials are touched only when the value changes.
func _update_px_per_rad(delta: float) -> void:
	_px_per_rad_accum += delta
	if _px_per_rad_accum < PX_PER_RAD_SEC:
		return
	_px_per_rad_accum = 0.0
	var cam: Camera3D = get_viewport().get_camera_3d()
	if cam == null:
		return
	# In the headset the eye's own projection gives the FOV (XRCamera3D.fov is not
	# the runtime's); its horizontal FOV against the per-eye render width. On the
	# desktop, Camera3D.fov is vertical (keep_aspect = KEEP_HEIGHT) against the height.
	var ppr: float = 0.0
	var xr: XRInterface = XRServer.primary_interface
	if xr != null and xr.is_initialized() and get_viewport().use_xr and xr.has_method("get_projection_for_view"):
		var rt: Vector2 = xr.get_render_target_size()
		if rt.x > 0.0 and rt.y > 0.0:
			var proj: Projection = xr.get_projection_for_view(0, rt.x / rt.y, cam.near, cam.far)
			ppr = OverviewLod.px_per_rad(rt.x, proj.get_fov())
	if ppr <= 0.0:
		ppr = OverviewLod.px_per_rad(float(get_viewport().get_visible_rect().size.y), cam.fov)
	if is_equal_approx(ppr, _px_per_rad):
		return
	_px_per_rad = ppr
	for mmi: MultiMeshInstance3D in [_impostors, _ribbons]:
		if mmi != null and mmi.material_override is ShaderMaterial:
			(mmi.material_override as ShaderMaterial).set_shader_parameter("px_per_rad", ppr)


# Build the reusable Label3D pool once. Anchors live in world space (siblings of
# GraphRoot) so their metre-sized text is unaffected by the graph fit scale.
func _init_label_pool() -> void:
	for i: int in range(LabelBudget.POOL_SIZE):
		var anchor := Node3D.new()
		anchor.name = "NodeLabel%d" % i
		anchor.visible = false
		var title := Label3D.new()
		title.name = "Title"
		title.billboard = BaseMaterial3D.BILLBOARD_ENABLED
		title.pixel_size = LABEL_TITLE_PX
		title.font_size = LABEL_TITLE_FONT
		title.outline_size = 8
		title.modulate = Color(1.0, 1.0, 1.0, 1.0)
		title.add_to_group(TextBatch.GROUP)
		anchor.add_child(title)
		var detail := Label3D.new()
		detail.name = "Detail"
		detail.billboard = BaseMaterial3D.BILLBOARD_ENABLED
		detail.pixel_size = LABEL_TITLE_PX
		detail.font_size = LABEL_DETAIL_FONT
		detail.outline_size = 6
		detail.position = Vector3(0.0, -LABEL_DETAIL_OFFSET_M, 0.0)
		detail.modulate = Color(0.8, 0.85, 0.95, 1.0)
		detail.add_to_group(TextBatch.GROUP)
		anchor.add_child(detail)
		add_child(anchor)
		_label_pool.append(anchor)
	_text_batch = TextBatch.new()
	add_child(_text_batch)
	_crowd = CrowdView.new()
	add_child(_crowd)


# The visible, online volumes whose nodes may be labelled, the focused one first: it has
# first call on the budget.
func _label_volumes() -> Array[StringName]:
	var out: Array[StringName] = []
	for vid: StringName in ([_focused_volume] as Array[StringName]) + VOLUME_ORDER:
		if out.has(vid) or not VolumePicker.pickable(_volumes.get(vid, null), _sources.get(vid, null)):
			continue
		var client: RefCounted = _sources[vid].conn.client
		if client != null:
			out.append(vid)
	return out


# The VisionClaw volume that draws `node_id`, by its class; the overlay volume when the
# class is not known.
func _volume_of_node(node_id: int) -> StringName:
	var cls: int = _vc_conn.class_of(node_id) if _vc_conn != null else -1
	if cls >= 0:
		for vid: StringName in VOLUME_ORDER:
			if VOLUME_BINDINGS[vid]["conn"] == &"visionclaw" and int(VOLUME_BINDINGS[vid]["mask"]) & (1 << cls):
				return vid
	return OVERLAY_VOLUME


# Which nodes have a title, and where (ADR-2188 D5, ADR-2186): the held, selected and hovered
# ones are pinned and get their detail line too; then the query's variables; then, for each visible
# volume, the nodes near the eye by rank, up to the budget. title_pick.rs chooses. A node's id
# names it only within its connection, so nodes are given as (index of the volume, id).
func _update_proximity_labels() -> void:
	if _label_pool.is_empty():
		return
	var cam: XRCamera3D = _find_xr_camera()
	var vols: Array[StringName] = _label_volumes()
	if cam == null or vols.is_empty():
		_hide_all_labels()
		return
	_sync_query_highlight()
	var cam_xf: Transform3D = cam.global_transform
	var clients: Array = []
	var xfs: Array = []
	var masks := PackedInt64Array()
	var radii := PackedFloat32Array()
	for vid: StringName in vols:
		clients.append(_sources[vid].conn.client)
		xfs.append(_content_xf(vid))
		masks.append(int(_sources[vid].mask))
		radii.append(_sources[vid].node_radius)
	var pinned := PackedInt32Array()
	for hand: int in 2:
		if _grab_id[hand] != -1 and vols.has(_grab_vol[hand]):
			pinned.append_array([vols.find(_grab_vol[hand]), _grab_id[hand]])
	if _sel_node >= 0 and vols.has(_sel_volume):
		pinned.append_array([vols.find(_sel_volume), _sel_node])
	if _last_targeted_id >= 0 and HighlightWriter.hover_live(_last_targeted_ms, Time.get_ticks_msec()) and vols.has(_last_targeted_vol):
		pinned.append_array([vols.find(_last_targeted_vol), _last_targeted_id])
	var marked := PackedInt32Array()
	for mid: int in _query.marked_ids() if _graph_here else []:
		var mvol: StringName = _volume_of_node(mid)
		if vols.has(mvol):
			marked.append_array([vols.find(mvol), mid])
	var grown: float = RoomSize.grown(_room_width_now())
	var shown: int = _title_picker.pick(clients, xfs, masks, radii,
		Vector2(ConnectionVolumeSource.SIZE_LO, ConnectionVolumeSource.SIZE_HI), pinned, marked,
		_focused_volume == vols[0], _label_budget, LabelBudget.LABEL_REACH_M * grown, cam_xf, _label_text_scale, grown, _other_texts())
	var at_vol: PackedInt32Array = _title_picker.volumes()
	var ids: PackedInt32Array = _title_picker.ids()
	var places: PackedVector3Array = _title_picker.places()
	var scales: PackedFloat32Array = _title_picker.scales()
	var near_ids: Dictionary = {}   # connection id -> labelled nodes near the eye
	_pinned_anchors.clear()
	for i: int in range(_label_pool.size()):
		var anchor: Node3D = _label_pool[i]
		anchor.visible = i < shown
		if anchor.visible:
			var is_pinned: bool = i < _title_picker.pinned_count()
			_place_label(anchor, vols[at_vol[i]], ids[i], places[i], scales[i], is_pinned, cam_xf, near_ids, grown)
			if is_pinned:
				_pinned_anchors.append(anchor)
	for cid: StringName in _conns:
		_set_labelled_nodes(_conns[cid], near_ids.get(cid, PackedInt32Array()))


# The people's names and the agents' badges, which a ranked title keeps clear of, as
# TitlePicker.pick takes them.
func _other_texts() -> PackedFloat32Array:
	var out := PackedFloat32Array()
	for label: Label3D in _name_labels() + _badge_labels():
		var letter: float = label.font_size * label.pixel_size
		var at: Vector3 = label.global_position
		out.append_array([at.x, at.y, at.z, letter, _text_batch.width_of(label),
			letter * BadgeRoom.LINE * (label.text.count("\n") + 1)])
	return out


# The shown names of the people, with their keys under them.
func _name_labels() -> Array[Label3D]:
	var out: Array[Label3D] = []
	for av: Node3D in _avatars.values():
		for label: Label3D in [av.nameplate, av.did_badge]:
			if label.is_visible_in_tree():
				out.append(label)
	return out


func _badge_labels() -> Array[Label3D]:
	var out: Array[Label3D] = []
	for agent: Node3D in _agents.values():
		if agent.badge.is_visible_in_tree():
			out.append(agent.badge)
	return out


# Fills one pooled anchor for node `node_id` of volume `vid`, whose title stands at `at`, `scale`
# times its own size. Adds
# the node to `near_ids` when its sphere should turn see-through.
func _place_label(anchor: Node3D, vid: StringName, node_id: int, at: Vector3, scale: float, is_pinned: bool, cam_xf: Transform3D, near_ids: Dictionary, grown: float) -> void:
	var src = _sources[vid]
	var client: RefCounted = src.conn.client
	var cid: StringName = VOLUME_BINDINGS[vid]["conn"]
	var is_vc: bool = cid == &"visionclaw"
	var title: Label3D = anchor.get_node("Title")
	var detail: Label3D = anchor.get_node("Detail")
	var text: String = client.label_of(node_id)
	if text.is_empty():
		text = "#%d" % node_id
	# Prefix a query variable's label with its ?vN badge so a marked node reads
	# as the variable it stands for.
	var vlabel: String = _query.var_name(node_id) if is_vc and _graph_here else ""
	title.text = text if vlabel == "" else "%s  %s" % [vlabel, text]
	# Fold badge: a representative shows "(+N)" for the members collapsed into it.
	if client.has_method("fold_badge_of"):
		var badge: int = client.fold_badge_of(node_id)
		if badge > 0:
			title.text += "  (+%d)" % badge
	# Detail line only on pinned labels (selected / hovered / held). Agent task line (ADR-140, Pillar 3 / P4) wins.
	var d: String = ""
	if is_pinned:
		d = client.detail_of(node_id)
		if is_vc and client.has_method("agent_task"):
			var task: String = client.agent_task(node_id)
			if task != "":
				d = task if client.agent_status(node_id) == AgentChoreography.ST_NO_WORD else "⚙ %s" % task
	detail.text = d
	detail.visible = d != ""
	var node_pos: Vector3 = _content_xf(vid) * src.position_of(node_id)
	# A detail line goes under the title, so the title moves up by as much.
	var up: float = LABEL_DETAIL_OFFSET_M * scale if detail.visible else 0.0
	title.pixel_size = LABEL_TITLE_PX * scale
	detail.pixel_size = LABEL_TITLE_PX * scale
	detail.position = Vector3(0.0, -LABEL_DETAIL_OFFSET_M * scale, 0.0)
	anchor.global_position = at + cam_xf.basis.y.normalized() * up
	# Fade with distance; pinned labels and query variables are always fully shown.
	var dist: float = cam_xf.origin.distance_to(node_pos)
	var a: float = 1.0 if is_pinned or vlabel != "" else LabelBudget.fade(dist, grown)
	title.modulate = Color(1.0, 1.0, 1.0, a)
	detail.modulate = Color(0.8, 0.85, 0.95, a)
	# A sphere this close can cover labels behind it, so it turns to glass; further out
	# the nodes stay solid.
	if a > LABEL_VISIBLE_MIN_A and dist <= LabelBudget.SPHERE_FADE_M:
		var near: PackedInt32Array = near_ids.get(cid, PackedInt32Array())
		near.append(node_id)
		near_ids[cid] = near


# ADR-2188 D4: query variables are the headset's search hits (SEARCH_HIT bit).
# Polled at the label cadence; the writer calls Rust only when the set changes.
## ADR-2189 headset-local controls: Fit (§3), the label budget and text size
## (Show › Labels & size), dwell and haptics (Settings › Comfort). Each
## is persisted in xr_prefs.cfg. Returns whether `action` was one of them.
func _handle_view_pref(action: String) -> bool:
	match action:
		"fit_view":
			var why: String = fit_focused_volume()
			if why != "" and hud != null:
				hud.flash_notice(why, 4.0)
		"label_budget_plus", "label_budget_minus":
			_label_budget = LabelBudget.step_budget(_label_budget, action.ends_with("plus"))
			XrPrefs.set_number(XrPrefs.KEY_LABEL_BUDGET, _label_budget)
		"label_text_plus", "label_text_minus":
			_label_text_scale = LabelBudget.step_text_scale(_label_text_scale, action.ends_with("plus"))
			XrPrefs.set_number(XrPrefs.KEY_LABEL_TEXT_SCALE, _label_text_scale)
		"room_size_plus", "room_size_minus":
			_choose_room_width(RoomSize.stepped(_room_width(), 1 if action.ends_with("plus") else -1))
		"dwell_plus", "dwell_minus":
			_set_dwell(_dwell_ms + (100 if action.ends_with("plus") else -100))
			XrPrefs.set_number(XrPrefs.KEY_DWELL_MS, _dwell_ms)
		"haptics_toggle":
			_haptics_on = not _haptics_on
			XrPrefs.set_flag(XrPrefs.KEY_HAPTICS, _haptics_on)
		_:
			return false
	_sync_view_pref_hud()
	if action.begins_with("label_"):
		_retitle()
	return true


# The wearer's own size, else the server's, else the setting's default (ADR-2271).
func _room_width() -> float:
	var own: float = RoomSize.usable(XrPrefs.get_number(XrPrefs.KEY_ROOM_WIDTH, 0.0))
	return own if own > 0.0 else (_server_room_width if _server_room_width > 0.0 else RoomSize.default_width())


# The size everybody has is nobody's own: whoever comes back to it follows it again.
func _choose_room_width(width: float) -> void:
	var shared: float = _server_room_width if _server_room_width > 0.0 else RoomSize.default_width()
	XrPrefs.set_number(XrPrefs.KEY_ROOM_WIDTH, 0.0 if is_equal_approx(width, shared) else width)
	_apply_room_width()


## The size stored on the server for everybody, 0 when there is none (GraphParity reads it).
func set_server_room_width(width: float) -> void:
	_server_room_width = width
	_apply_room_width()


func _apply_room_width() -> void:
	var width: float = _room_width()
	if _portals != null and not is_equal_approx(_portals.room_width, width):
		if _portals.room_corner() > 0.0:
			_release_grab()  # the content rescales under the hand
			_end_two_hand()
		_portals.set_room_width(width)
	_sync_view_pref_hud()


## Shows no ranked labels, or as many as the wearer chose, until the app is closed. The
## stored number is not touched (hold to talk, ADR-2262).
func show_labels(on: bool) -> void:
	_label_budget = _stored_label_budget() if on else 0
	if on and _label_budget == 0:
		_label_budget = LabelBudget.DEFAULT_BUDGET
	_sync_view_pref_hud()
	_retitle()


func _stored_label_budget() -> int:
	return clampi(int(XrPrefs.get_number(XrPrefs.KEY_LABEL_BUDGET, LabelBudget.DEFAULT_BUDGET)), 0, LabelBudget.DEFAULT_BUDGET)


func _edge_pref_key() -> String:
	return "edge_budget_hmd" if get_viewport().use_xr else "edge_budget_desktop"


func _step_edge_budget(direction: int) -> void:
	var choices := OverviewLod.EDGE_BUDGETS
	_edge_budget = choices[clampi(choices.find(_edge_budget) + direction, 0, choices.size() - 1)]
	XrPrefs.set_number(_edge_pref_key(), _edge_budget)
	for src in _sources.values():
		src.edge_budget = _edge_budget
		src.invalidate()
	_refresh_controls_status()


func _update_filter_view() -> void:
	for conn in _conns.values():
		if conn.client != null and conn.client.has_method("set_hide_filtered"):
			conn.client.set_hide_filtered(_hide_filtered)
	for src in _sources.values():
		src.invalidate()
	_refresh_controls_status()


## Fit (ADR-2189 §3): undo the two-hand turn and scale (which moves the whole volume
## arrangement, or the room one is in, and which Reset Layout leaves alone) and refit the focused volume's
## content to its box. The physics layout is not touched. ADR-2180's fit scopes
## (focus body, both graphs, whole scene) are not built in XR. "" when done or under way,
## else why it is not.
func fit_focused_volume() -> String:
	if _portals != null and _portals.is_transitioning() and _portals.is_entered():
		return "Wait until the view has changed."
	_release_grab()  # the content rescales under the hand
	if _entered_volume() != &"":
		_fit_space()
	else:
		_fit_ring()
	var v: Node3D = _volumes.get(_focused_volume, null)
	if v == null:
		v = _volumes.get(OVERLAY_VOLUME, null)
	if v != null and v.has_method("refit"):
		v.refit()
	return ""


# The space back to its own size and place. In the dark, because the wearer stands in it.
func _fit_space() -> void:
	var width: float = _portals.room_width
	_two_hand_active = false
	var turned: Transform3D = _arrangement.transform
	if turned.is_equal_approx(_arrangement_home):
		return
	_portals.change_in_dark(func() -> void:
		_put_space(_arrangement_home)
		_history.push("fitting the view", _space_now(), _put_space.bind(turned),
				func() -> bool: return _arrangement.transform == _arrangement_home and not _two_hand_active \
						and _portals.room_width == width)  # in another size it would be another scale
		_sync_back())


func _put_space(xf: Transform3D) -> void:
	_arrangement.transform = xf
	_portals.remember_by_hand()


func _fit_ring() -> void:
	var by_hand: bool = _manual_transform
	_manual_transform = false
	_two_hand_active = false
	_manip_session_base_scale = -1.0
	if _arrangement != null:
		var turned: Transform3D = _arrangement.transform
		_arrangement.transform = _arrangement_home
		if not turned.is_equal_approx(_arrangement_home):  # else there is nothing to undo
			_history.push("fitting the view", _space_now(), func() -> void:
				_arrangement.transform = turned
				_manual_transform = by_hand,
				func() -> bool: return _arrangement.transform == _arrangement_home and not _two_hand_active)
		_sync_back()


func _set_dwell(ms: int) -> void:
	_dwell_ms = clampi(ms, 400, 800)
	if _selection != null and _selection.has_method("set_dwell_ms"):
		_dwell_ms = int(_selection.set_dwell_ms(_dwell_ms))


## Read the stored ADR-2189 view preferences and apply them (boot).
func _apply_view_prefs() -> void:
	var saved := int(XrPrefs.get_number(_edge_pref_key(), OverviewLod.EDGE_DEFAULT))
	_edge_budget = saved if saved in OverviewLod.EDGE_BUDGETS else OverviewLod.EDGE_DEFAULT
	_label_budget = _stored_label_budget()
	_label_text_scale = LabelBudget.snap_text_scale(XrPrefs.get_number(XrPrefs.KEY_LABEL_TEXT_SCALE, 1.0))
	_set_dwell(int(XrPrefs.get_number(XrPrefs.KEY_DWELL_MS, 600)))
	_haptics_on = XrPrefs.get_flag(XrPrefs.KEY_HAPTICS, true)
	_apply_room_width()


# Show › Colours: the VisionClaw colour mode persists (ADR-2189 audit
# finding 13). Only for the VisionClaw backend: a Codescape switch re-applies that
# backend's own palette (graph_parity apply_backend_palette).
func _store_colour_mode() -> void:
	if _binary_client != null and _binary_client.has_method("get_color_mode") and _volume_mode(_focused_volume) == "visionclaw":
		XrPrefs.set_number(XrPrefs.KEY_COLOUR_MODE, int(_binary_client.get_color_mode()))


func _restore_colour_mode() -> void:
	if not XrPrefs.has_value(XrPrefs.KEY_COLOUR_MODE) or _binary_client == null or not _binary_client.has_method("set_color_mode"):
		return
	_binary_client.set_color_mode(clampi(int(XrPrefs.get_number(XrPrefs.KEY_COLOUR_MODE, 0)), 0, 2))
	if _parity != null and _parity.has_method("_refresh_hud"):
		_parity._refresh_hud()


func _sync_view_pref_hud() -> void:
	if hud == null:
		return
	if hud.has_method("set_label_controls"):
		hud.set_label_controls(_label_budget, _label_text_scale)
	if hud.has_method("set_room_size"):
		hud.set_room_size(RoomSize.words(_room_width()))
	if hud.has_method("set_headset_controls"):
		hud.set_headset_controls(_dwell_ms, _haptics_on)


func _sync_query_highlight() -> void:
	if _vc_conn == null or _query == null:
		return
	var ids := PackedInt32Array()
	for mid: int in _query.marked_ids():
		ids.append(mid)
	_hl_writer.write(_vc_conn.conn_id, _binary_client, HighlightWriter.SEARCH_HIT, ids)


# ADR-2188 D4: the hovered node (HOVERED bit) on the connection whose volume the ray
# hit, cleared once the ray has not reported it for HOVER_HOLD_MS. Integer compares
# per frame; Rust is called only when the hovered id changes.
func _update_hover_highlight() -> void:
	var live: bool = HighlightWriter.hover_live(_last_targeted_ms, Time.get_ticks_msec())
	var want_id: int = _last_targeted_id if live else -1
	if want_id == _hover_hl_id and (want_id < 0 or _last_targeted_vol == _hover_hl_vol):
		return
	var want_conn: StringName = &""
	if live and VOLUME_BINDINGS.has(_last_targeted_vol):
		want_conn = VOLUME_BINDINGS[_last_targeted_vol]["conn"]
	_hover_hl_vol = _last_targeted_vol if live else &""
	if _hover_hl_conn != &"" and _hover_hl_conn != want_conn:
		var old: Node = _conns.get(_hover_hl_conn, null)
		if old != null:
			_hl_writer.write(_hover_hl_conn, old.client, HighlightWriter.HOVERED, PackedInt32Array())
	_hover_hl_id = want_id
	_hover_hl_conn = want_conn
	var conn: Node = _conns.get(want_conn, null)
	if conn != null:
		var ids := PackedInt32Array([want_id]) if want_id >= 0 else PackedInt32Array()
		_hl_writer.write(want_conn, conn.client, HighlightWriter.HOVERED, ids)


# ADR-2188 D4: the selected node (SELECTED) and its direct neighbours
# (FOCUS_NEIGHBOUR) on its own connection; both cleared on every other connection.
# Event-driven: runs on select and clear only.
func _write_selection_highlight() -> void:
	for cid: StringName in _conns:
		var conn: Node = _conns[cid]
		if conn == null or conn.client == null:
			continue
		if cid == _sel_conn and _sel_node >= 0:
			_hl_writer.write(cid, conn.client, HighlightWriter.SELECTED, PackedInt32Array([_sel_node]))
			_hl_writer.write(cid, conn.client, HighlightWriter.FOCUS_NEIGHBOUR, HighlightWriter.neighbours_for(conn.client, _sel_node))
		else:
			_hl_writer.write(cid, conn.client, HighlightWriter.SELECTED, PackedInt32Array())
			_hl_writer.write(cid, conn.client, HighlightWriter.FOCUS_NEIGHBOUR, PackedInt32Array())


func _hide_all_labels() -> void:
	for anchor: Node3D in _label_pool:
		anchor.visible = false
	for cid: StringName in _conns:
		_set_labelled_nodes(_conns[cid], PackedInt32Array())


# Near label fade: labelled nodes within LabelBudget.SPHERE_FADE_M drop to 30 % alpha
# (Rust LABEL_FADE_ALPHA) so a sphere at arm's length does not hide the labels behind it.
# Rust eases the alpha and routes those nodes to the transparent NodesFadedMulti pass
# (see _update_multimesh); the opaque NodesMulti material never changes.
func _set_labelled_nodes(conn: Node, ids: PackedInt32Array) -> void:
	if conn != null and conn.client != null and conn.client.has_method("set_labelled"):
		conn.client.set_labelled(ids)


# Eye-gaze capability probe (copresence brief §Godot API availability; the
# godot #113717 hazard). Query support ONLY here — after OpenXR init in
# XRBoot — and feed the flag to the Rust gaze resolver, which keeps head-gaze
# primary and degrades eye-gaze to head unless supported. We never enable the
# XR_EXT_eye_gaze_interaction action-map binding blindly: the extension stays
# off on runtimes that report no support (SteamVR on the Vive, Quest 3), so the
# action-map error can never fire.
func _probe_eye_gaze() -> void:
	var xr: XRInterface = XRServer.find_interface("OpenXR")
	if xr != null and xr.has_method("is_eye_gaze_interaction_supported"):
		_eye_gaze_supported = xr.is_eye_gaze_interaction_supported()
	else:
		_eye_gaze_supported = false
	if _gaze_tracker != null and _gaze_tracker.has_method("set_eye_gaze_supported"):
		_gaze_tracker.set_eye_gaze_supported(_eye_gaze_supported)
	if not _eye_gaze_supported:
		print("GraphScene: eye-gaze unsupported by this OpenXR runtime -- head-gaze primary")


func _ensure_beat() -> void:
	if _beat != null:
		return
	_beat = BeatPulseScript.new()
	_beat.name = "BeatPulse"
	add_child(_beat)
	_beat.setup(self, _binary_client, hud, left_controller, right_controller, agent_effects_root, _graph_centre_world)
	# The memory cloud's route pulses on the same beat (is_locked/beat_phase/beat_pulse).
	if _memory_cloud != null:
		_memory_cloud.beat_source = _beat


# Mute covers everything here that opens a microphone. The beat goes first, or it would take
# up the microphone that voice lets go of.
func _set_muted(on: bool) -> void:
	_beat.set_muted(on)
	_voice.set_muted(on)
	if hud != null and hud.has_method("set_muted"):
		hud.set_muted(on)


func _wire_hud() -> void:
	if hud == null:
		return
	connection_status_changed.connect(hud._on_connection_status)
	avatar_count_changed.connect(hud.set_avatar_count)
	if hud.has_signal("join_requested"):
		hud.join_requested.connect(_on_hud_join_requested)
	if hud.has_signal("mute_toggled"):
		hud.mute_toggled.connect(func(on: bool) -> void:
			_set_muted(on)
			XrPrefs.set_flag(XrPrefs.KEY_MIC_MUTED, on))
	if hud.has_method("configure_intervention"):
		hud.configure_intervention(_http_base(), _nostr_auth)
	if "decision_blocked" in hud:
		hud.decision_blocked = _decision_blocked
	if hud.has_signal("control_pressed"):
		hud.control_pressed.connect(_on_hud_control)
	if hud.has_signal("reconnect_pressed"):
		hud.reconnect_pressed.connect(_on_hud_reconnect)
	_sync_hud_backend()
	_refresh_controls_status()


# Push the focused volume's connection to the HUD: volume row, status line and
# the capability table its controls grey against. VisionClaw-bound requests
# (intervention, memory) always go to the VisionClaw connection.
func _sync_hud_backend() -> void:
	var conn: Node = _conn_for_volume(_focused_volume)
	_show_build_stamp()
	if hud != null:
		if hud.has_method("set_volume_state"):
			hud.set_volume_state(_focused_volume, _volume_states())
		if hud.has_method("configure_intervention"):
			hud.configure_intervention(_http_base(), _nostr_auth)
		if hud.has_method("set_backend_capabilities") and conn != null:
			hud.set_backend_capabilities(conn.caps)
	# The memory layers were configured once in _ready; follow the live base so a
	# switch never leaves them posting to the previous origin, and fold the cloud
	# away where the route does not exist.
	if _memory_cloud != null:
		_memory_cloud.configure(_http_base(), Callable(self, "_auth_headers"))
		if not backend_supports(BackendCaps.MEMORY_CLOUD) and _memory_cloud.is_enabled():
			_memory_cloud.set_enabled(false)
			_refresh_memory_cloud_hud()
	if _memory_search != null and _memory_search.has_method("set_http_base"):
		_memory_search.set_http_base(_http_base())


## Session header: the deployed commit, export and library build times, and the
## VisionClaw backend this client is actually using (its live ws base, so a
## backend switch shows at once). Printed to the log once per change too.
func _show_build_stamp() -> void:
	var backend: String = _vc_conn.ws_base if _vc_conn != null else _vc_base()
	var text: String = BuildStamp.line(BuildStamp.load_stamp(), BuildStamp.library_mtime(), backend)
	if text == _build_stamp_line:
		return
	_build_stamp_line = text
	print("GraphScene: %s" % text)
	if hud != null and hud.has_method("set_build_info"):
		hud.set_build_info(text)


## Whether the focused volume's connection serves `cap` (a BackendCaps key).
## Read by graph_parity.gd before its own polls and writes, and by the HUD.
func backend_supports(cap: String) -> bool:
	var conn: Node = _conn_for_volume(_focused_volume)
	if conn == null:
		return BackendCaps.supports(BackendCaps.for_mode(_volume_mode(_focused_volume)), cap)
	return conn.supports(cap)


# One gate for every server-bound request, per volume (ADR-2159 D2): true when
# the volume's connection serves `cap`; otherwise the connection emits
# `refused` (unless `quiet`), which the HUD shows, and nothing is sent.
func _gate_for_volume(volume_id: StringName, cap: String, label: String, quiet: bool = false) -> bool:
	var conn: Node = _conn_for_volume(volume_id)
	if conn == null:
		# Before _ready builds the connections (a scene driven without the tree),
		# answer from the binding's capability table; nothing can be refused aloud.
		return BackendCaps.supports(BackendCaps.for_mode(_volume_mode(volume_id)), cap)
	return conn.gate(cap, label, quiet)


# Backend mode of a volume's connection; connection ids are the mode names.
func _volume_mode(volume_id: StringName) -> String:
	return String(VOLUME_BINDINGS.get(volume_id, {}).get("conn", &"visionclaw"))


func _conn_for_volume(volume_id: StringName) -> Node:
	var b: Dictionary = VOLUME_BINDINGS.get(volume_id, {})
	if b.is_empty():
		return null
	return _conns.get(b["conn"], null)


func _on_conn_refused(conn_id: StringName, _cap: String, label: String) -> void:
	var conn: Node = _conns.get(conn_id, null)
	var who: String = conn.display_name() if conn != null else String(conn_id)
	if hud != null and hud.has_method("flash_notice"):
		hud.flash_notice("Not on %s: %s" % [who, label], 4.0)


# Operator pressed Reconnect on the Session tab: force-reconnect both sockets now.
func _on_hud_reconnect() -> void:
	if _guide != null:
		if not _guide.has_server():
			_guide.ask_first_address()
			return
		_guide.asked_again()
	_reset_reconnect_state()
	_attempt_connect()


## Dial again at the wearer's request. A graph that is up is left alone: only the room is missing.
func redial() -> void:
	if _vc_conn.is_connected_now():
		_reset_reconnect_state()
		_connect_presence()
		# A source with a certificate of its own waits for this too.
		for conn: Node in _conns.values():
			conn.resume()
	else:
		_on_hud_reconnect()


## Leave the present server for the one HeadsetConfig now names.
func use_server() -> void:
	for conn: Node in _conns.values():
		conn.close()
	_vc_conn.ws_base = _vc_base()
	_cs_conn.ws_base = _cs_base()
	# Another server, and perhaps another person: nothing of the last one stays to be read.
	_history.clear()
	_end_two_hand()
	if _portals != null:
		_portals.forget_by_hand()
	_clear_query()
	if _find_last != "":
		_find_last = "find_top"  # what was typed was the last person's
	_document_node = {}
	if hud != null:
		hud.forget_server()
	if _memory_search != null:
		_memory_search.forget()
	_clear_graph_mirror()
	if _voice != null:
		_voice.server_changed()
	if _parity != null:
		_parity.on_backend_switched()  # its shared settings, the room's size among them
	_start.start_over()
	_sync_hud_backend()
	_connect_from_env()


# HUD volume row: "volume_toggle:<id>" shows/hides a volume (a hidden volume
# stops packing, ADR-2159 D4); "volume_focus:<id>" focuses it, which picks the
# connection the HUD's global controls gate against.
func _on_volume_action(action: String) -> void:
	if action.begins_with("volume_toggle:"):
		var vid := StringName(action.substr(14))
		var v: Node3D = _volumes.get(vid, null)
		if v != null:
			v.request_visible(not v.visible_state)
			if not v.visible_state and _box_grab_vid == vid:
				_end_box_grip()
			if not v.visible_state and _sel_volume == vid:
				clear_volume_selection()
			if not v.visible_state and _sources.has(vid):
				_sources[vid].clear_instances()
				_release_grab(vid)
				if vid == OVERLAY_VOLUME:
					_empty_overlay_slot(_sources[vid])
					_hide_all_labels()
	elif action.begins_with("volume_focus:"):
		var fid := StringName(action.substr(13))
		if _volumes.has(fid):
			_focused_volume = fid
			for id: StringName in _volumes:
				_volumes[id].set_focused(id == fid)
	elif action.begins_with("volume_enter:"):
		enter_volume_space(StringName(action.substr(13)))
	elif action == "volume_leave":
		leave_volume_space()
	elif action.begins_with("volume_front:"):
		# Feature 5: the box eases to the 0° slot; the one there takes its slot.
		var front := StringName(action.substr(13))
		if _arrangement != null and _volumes.has(front) and _any_grab_id() == -1:
			if _box_grab_vid == front:
				_end_box_grip()
			var before: Dictionary = _arrangement.snapshot()
			_bring_to_front(front)
			var after: Dictionary = _arrangement.snapshot()
			if _arrangement.still_as(before, after):
				_history.push("bringing %s to the front" % VOLUME_BINDINGS[front]["name"], _space_now(),
						_arrangement.take_back.bind(before, after), _arrangement.still_as.bind(before, after))
				_sync_back()
	_sync_hud_backend()
	_refresh_controls_status()


# HUD control-panel actions. Physics actions POST/PUT to the backend on the
# dedicated _physics_http; visual actions mutate a runtime factor and re-slice /
# re-scale on the spot (no HTTP, work only on press). Status label refreshed after
# every press.
## Send the quality grey-out filter on every live graph connection (ADR-2183 D1,
## ADR-2188 D4). filter_update is graph-wide, so each volume's socket gets it.
## Returns how many connections accepted the frame.
func send_quality_filter(enabled: bool) -> int:
	var sent := 0
	for conn in _conns.values():
		if conn != null and conn.has_method("set_quality_filter") and conn.set_quality_filter(enabled, _quality_threshold):
			sent += 1
	return sent


func _on_hud_control(action: String) -> void:
	# Feature 3 — type show/hide filter. "type_toggle:<class>:<1|0>" (1 = visible).
	if action.begins_with("type_toggle:"):
		_apply_type_toggle(action.substr(12))
		return
	# ADR-2183 D1 / ADR-2188 D4: the quality filter greys nodes out locally at once
	# and tells the server. "quality_filter:<1|0>". The reply arrives as
	# filter_update_success + a filtered initialGraphLoad, both handled in
	# graph_parity.gd.
	if action.begins_with("quality_filter:"):
		_quality_enabled = action.ends_with(":1")
		send_quality_filter(_quality_enabled)
		_update_filter_view()
		return
	if action == "hide_filtered":
		_hide_filtered = not _hide_filtered
		_update_filter_view()
		return
	if action in ["threshold_plus", "threshold_minus"]:
		var delta := QUALITY_STEP if action == "threshold_plus" else -QUALITY_STEP
		_quality_threshold = clampf(snappedf(_quality_threshold + delta, QUALITY_STEP), 0.0, 1.0)
		if _quality_enabled:
			send_quality_filter(true)
		_update_filter_view()
		return
	if action.begins_with("volume_"):
		_on_volume_action(action)
		return
	if action == "splat_toggle":
		toggle_splat_scene()
		return
	if action == "splat_enter":
		enter_volume_space(SplatVolumeScript.VOLUME_ID)
		return
	if action == "splat_merge":
		toggle_merged_splat_space()
		_sync_hud_splat()
		return
	if action == "splat_scale_down" or action == "splat_scale_up":
		step_merged_splat_scale(-1 if action == "splat_scale_down" else 1)
		return
	if action == "splat_leave":
		leave_volume_space()
		return
	if action == "cross_links_toggle":
		_set_cross_links(not (_link_layer != null and _link_layer.is_enabled()))
		return
	if _handle_view_pref(action):
		return
	if action == "back":
		var why: String = _press_back()
		if why != "":
			hud.flash_notice(why, 4.0)
		return
	if action.begins_with("find_"):
		_on_find(action)
		return
	if action == "query_edges":
		_on_radial_item_selected("qb_toggle_edges")
		return
	# The arrangement half of Reset Layout is local and runs for every focused
	# volume; the physics half below is gated on the focused connection.
	if action == "reset_layout":
		reset_volume_layout()
	var needed: String = BackendCaps.cap_for_action(action)
	if not needed.is_empty() and not _gate_for_volume(_focused_volume, needed, action.get_slice(":", 0).replace("_", " ")):
		return
	if _parity != null and _parity.handle_control(action):
		if action == "color_mode_toggle":
			_store_colour_mode()
			_say_when_no_communities()
		return
	if action.begins_with("beat_") or action.begins_with("memory_bursts:"):
		if _beat != null:
			_beat.on_hud_action(action)
		return
	if action.begins_with("spoken_replies:"):
		_voice.set_replies(action.ends_with(":1"))
		return
	if action.begins_with("voice:"):
		_voice.set_on(action.ends_with(":1"))
		return
	# A row of the Agents place.
	if action.begins_with("teleport:"):
		_teleport_to_node(int(action.substr(9)))
		return
	if action.begins_with("memory_preset:") or action.begins_with("memory_hit:") or action.begins_with("memory_typed:"):
		if _memory_search != null and _memory_search.handle_control(action):
			_refresh_memory_cloud_hud()
		return
	# Comfort toggles are owned by spatial_environment.gd (its own connection to
	# control_pressed); not unknown, so no warning.
	if action.begins_with("visual_motion:") or action.begins_with("visual_quality:"):
		_refresh_reduced_motion.call_deferred()
		return
	if action.begins_with("passthrough:"):
		XrPrefs.set_flag(XrPrefs.KEY_PASSTHROUGH, _room.set_on(action.ends_with(":1")))
		hud.set_passthrough(_room.offered(), _room.on)
		return
	match action:
		"server_address":
			_guide.ask_address()
		"reset_layout":
			_request_physics_reset()
		"spread_plus":
			_request_spread(1)
		"spread_minus":
			_request_spread(-1)
		"motion_plus":
			_request_motion(1)
		"motion_minus":
			_request_motion(-1)
		"edges_plus", "edges_minus":
			_step_edge_budget(1 if action == "edges_plus" else -1)
		"node_size_plus":
			_node_size_factor = clampf(_node_size_factor * 1.25, NODE_SIZE_FACTOR_MIN, NODE_SIZE_FACTOR_MAX)
		"node_size_minus":
			_node_size_factor = clampf(_node_size_factor * 0.8, NODE_SIZE_FACTOR_MIN, NODE_SIZE_FACTOR_MAX)
		"rest_toggle":
			_request_rest_toggle()
		"hierarchy_toggle":
			_request_hierarchy_toggle()
		"shells_plus":
			_request_shells(1)
		"shells_minus":
			_request_shells(-1)
		"planes_toggle":
			_request_planes_toggle()
		"plane_gap_plus":
			_request_plane_gap(1)
		"plane_gap_minus":
			_request_plane_gap(-1)
		"radial_dag":
			_post_radial({"mode": "dagRank", "transitionMs": 800})
		"radial_type":
			_post_radial({"mode": "typeTier", "transitionMs": 800})
		"radial_ego":
			if _radial_node_id < 0:
				push_warning("GraphScene: arranging round a node needs that node's menu")
			else:
				_post_radial({"mode": "ego", "focusNode": _radial_node_id, "transitionMs": 800})
		"radial_off":
			if _put_physics_body({"dagBiasK": 0.0}):
				_physics_staged = {"_dag_bias_on": false}
		"flat_toggle":
			_request_flat_toggle()
		"layout_mode_cycle":
			_request_layout_mode_cycle()
		"cycles_toggle":
			_request_cycles_toggle()
		"cycles_refresh":
			if _cycles_active():
				_fetch_cycles()
		"fold_plus":
			_request_fold(1)
		"fold_minus":
			_request_fold(-1)
		"memory_cloud_toggle":
			if _memory_cloud != null:
				_memory_cloud.set_enabled(not _memory_cloud.is_enabled())
				_refresh_memory_cloud_hud()
		"memory_cloud_colour":
			if _memory_cloud != null:
				_memory_cloud.cycle_colour_mode()
				_refresh_memory_cloud_hud()
		_:
			push_warning("GraphScene: unknown HUD control '%s'" % action)
	_refresh_controls_status()


# Push the memory-cloud button labels (state, colour mode) to the HUD.
func _refresh_memory_cloud_hud() -> void:
	if hud != null and _memory_cloud != null and hud.has_method("set_memory_cloud_state"):
		hud.set_memory_cloud_state(_memory_cloud.is_enabled(), _memory_cloud.status_label(), _memory_cloud.colour_mode_label())


# Apply a type show/hide toggle "<class>:<1|0>" to the render store. Class codes
# mirror render_store::KIND_* (0 knowledge / 1 ontology / 2 agent). A rebuild of
# the draw list happens on the next frame (the volume sources re-read their ids).
func _apply_type_toggle(spec: String) -> void:
	if _binary_client == null or not _binary_client.has_method("set_type_visible"):
		return
	var parts := spec.split(":")
	if parts.size() < 2:
		return
	var class_code: int = int({"knowledge": 0, "ontology": 1, "agent": 2}.get(parts[0], -1))
	if class_code < 0:
		return
	var visible: bool = parts[1] == "1"
	_binary_client.set_type_visible(class_code, visible)
	_hidden_types[class_code] = not visible
	for hand: int in 2:  # nobody drags what they cannot see
		if not visible and _grab_id[hand] != -1 and _shares_ids(_grab_vol[hand]) \
				and _vc_conn.class_of(_grab_id[hand]) == class_code:
			_end_grab(hand)
	# Agent type (2): also toggle the embodiments and their work-cue effects so
	# they hide alongside the Rust render store's MultiMesh spheres. Visual only:
	# the choreography, registry and selection handles keep running untouched.
	if class_code == 2:
		if agents_root != null:
			agents_root.visible = visible
		if agent_effects_root != null:
			agent_effects_root.visible = visible
	# Force the draw domain to rebuild so hidden-class nodes drop immediately.
	_selection_dirty = true


# Every node the server has sent a position for (0 before the first frame).
func _known_nodes() -> int:
	return _binary_client.node_count() if _binary_client != null else 0


func _refresh_controls_status() -> void:
	if hud == null:
		return
	if hud.has_method("set_control_values"):
		var doing: String = _physics_state_text if not _physics_state_text.is_empty() else "not known"
		var err: String = "" if _last_write_error.is_empty() else "\nLast change refused: " + _last_write_error
		hud.set_control_values({
			"spread": _scaling_ratio if _lin_log else _repel_k, "motion": _motion_at(), "shells": _spheres_apart(), "gap": _plane_spacing, "shells_act": _spheres_act(),
			"physics": doing + (", a change is on its way" if _physics_pending or _fold_pending else ""),
			"node_size": _node_size_factor, "edge_budget": _edge_budget,
			"threshold": _quality_threshold, "hide_filtered": _hide_filtered, "drawn": _nodes_drawn,
			"details": "Nodes: %d drawn across visible boxes\nPhysics: %s, %s, depth %.2f%s" % [
				_nodes_drawn, doing,
				"repulsion %.2f" % _scaling_ratio if _lin_log else "repulsion %.0f, rest length %.0f" % [_repel_k, _rest_length],
				_z_compression, err]})
	# Press-only, no per-frame cost.
	if hud.has_method("set_control_states"):
		hud.set_control_states(_dag_bias_on, _z_compression < Z_COMPRESSION_FULL_3D, not is_zero_approx(_plane_bias_k), _spheres_act() and not _dag_bias_on)
	if hud.has_method("set_rest_state"):
		hud.set_rest_state(_rest_when_settled)
	if hud.has_method("set_layout_mode_label"):
		var mode: String = PhysicsFields.layout_modes()[_layout_mode_idx]
		hud.set_layout_mode_label(String(LAYOUT_MODE_LABELS.get(mode, mode)))
	if hud.has_method("set_fold_state"):
		hud.set_fold_state(_fold_level)
	if hud.has_method("set_cycles_state"):
		hud.set_cycles_state(_cycles_active(), _cycles_pending, _cycles_count)


# Fold ±: step the density ladder by `delta`, clamped [0,3]. GETs the server fold
# plan for the target level (passing the current pinned ids so pinned nodes are
# promoted to representatives) and commits _fold_level only on a 2xx, mirroring the
# physics one-in-flight discipline. Level 0 short-circuits: clear the plan locally,
# no HTTP needed.
func _request_fold(delta: int) -> void:
	if not _gate_for_volume(_focused_volume, BackendCaps.FOLD, "fold levels"):
		return
	if _fold_pending:
		push_warning("GraphScene: fold change already in flight; ignoring")
		return
	# Suppress ladder steps while a node grab or a two-hand graph manipulation owns
	# the hands: a fold transition re-seeds/animates positions, which would fight the
	# grab's optimistic pin and the manip's reference-frame lock (Phase-0 design).
	if _any_grab_id() != -1 or _two_hand_active:
		push_warning("GraphScene: fold suppressed during grab / two-hand manip")
		return
	var target: int = clampi(_fold_level + delta, FOLD_LEVEL_MIN, FOLD_LEVEL_MAX)
	if target == _fold_level:
		return  # already at a ladder rail — no redundant fetch
	if target == 0:
		# ∅: no groups to fetch — clear the plan directly and force one rebuild.
		if _binary_client != null and _binary_client.has_method("clear_fold_plan"):
			_binary_client.clear_fold_plan()
		_fold_level = 0
		_selection_dirty = true
		return
	if _fold_http == null:
		return
	var pinned_csv := _pinned_ids_csv()
	var url := "%s/api/graph/fold?level=%d" % [_http_base(), target]
	if pinned_csv != "":
		url += "&pinned=" + pinned_csv
	var headers := _auth_headers(url, "GET", "")
	var err := _fold_http.request(url, headers, HTTPClient.METHOD_GET)
	if err != OK:
		push_warning("GraphScene: fold GET failed to start (%d)" % err)
		return
	_fold_pending = true
	_fold_staged_level = target


# Comma-separated list of this session's pinned node ids (empty when none), for
# the fold endpoint's ?pinned= param so pinned nodes are promoted, never folded.
func _pinned_ids_csv() -> String:
	if _node_menu.pinned.is_empty():
		return ""
	var parts := PackedStringArray()
	for id: int in _node_menu.pinned.values():
		parts.push_back(str(id))
	return ",".join(parts)


# Fold GET resolved. On 2xx, parse {hidden, groups:[{representativeId, memberIds,
# ...}]} into flat (hidden, members, reps) arrays and hand them to the Rust store,
# then commit _fold_level. Snap transition this phase (members vanish / appear
# instantly); animation is Phase 3. A failed/timed-out fetch discards the staged
# level so the tracked state never diverges from what was applied.
func _on_fold_completed(result: int, response_code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	_fold_pending = false
	var ok := result == HTTPRequest.RESULT_SUCCESS and response_code >= 200 and response_code < 300
	if not ok:
		push_warning("GraphScene: fold request failed (result=%d code=%d)" % [result, response_code])
		_refresh_controls_status()
		return
	var parsed: Variant = JSON.parse_string(body.get_string_from_utf8())
	if typeof(parsed) != TYPE_DICTIONARY:
		push_warning("GraphScene: fold response was not a JSON object")
		_refresh_controls_status()
		return
	var hidden := PackedInt32Array()
	for h: Variant in parsed.get("hidden", []):
		hidden.push_back(int(h))
	var members := PackedInt32Array()
	var reps := PackedInt32Array()
	for g: Variant in parsed.get("groups", []):
		if typeof(g) != TYPE_DICTIONARY:
			continue
		var rep: int = int(g.get("representativeId", 0))
		for m: Variant in g.get("memberIds", []):
			members.push_back(int(m))
			reps.push_back(rep)
	if _binary_client != null and _binary_client.has_method("set_fold_plan"):
		_binary_client.set_fold_plan(hidden, members, reps)
		_folded = {}
		for id: int in hidden:
			_folded[id] = true
		for i: int in members.size():
			if members[i] != reps[i]:
				_folded[members[i]] = true
		for hand: int in 2:  # nor a node folded away
			if _shares_ids(_grab_vol[hand]) and _folded.has(_grab_id[hand]):
				_end_grab(hand)
	_fold_level = _fold_staged_level
	_selection_dirty = true  # force one node/edge buffer rebuild with the new plan
	_refresh_controls_status()


# Cycles toggle: off -> fetch the server's cycle report and light the overlay;
# on -> clear it. The overlay is committed only on a 2xx, so the button face never
# claims a state the renderer is not showing.
func _request_cycles_toggle() -> void:
	if _cycles_active():
		_cycles_count = 0
		if _binary_client != null and _binary_client.has_method("clear_cycle_overlay"):
			_binary_client.clear_cycle_overlay()
		_selection_dirty = true
		_refresh_controls_status()
		return
	_fetch_cycles()


# The Rust store owns whether the overlay is on (a full store reset clears it), so
# read it from there rather than shadowing it in a flag that could go stale.
func _cycles_active() -> bool:
	return _binary_client != null and _binary_client.has_method("cycle_overlay_active") and _binary_client.cycle_overlay_active()


# GET {base}/api/analytics/cycles (subsumption edges by default; the server owns the analysis).
func _fetch_cycles() -> void:
	if _cycles_http == null or _cycles_pending:
		return
	if not _gate_for_volume(_focused_volume, BackendCaps.CYCLES, "cycle analysis"):
		return
	var url := "%s/api/analytics/cycles" % _http_base()
	var headers := _auth_headers(url, "GET", "")
	var err := _cycles_http.request(url, headers, HTTPClient.METHOD_GET)
	if err != OK:
		push_warning("GraphScene: cycles GET failed to start (%d)" % err)
		return
	_cycles_pending = true
	_refresh_controls_status()


# The endpoint answers the standard envelope: {"success":true,"data":{"cyclicNodeIds":[...],...}}.
func _on_cycles_completed(result: int, response_code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	_cycles_pending = false
	var ok := result == HTTPRequest.RESULT_SUCCESS and response_code >= 200 and response_code < 300
	var parsed: Variant = JSON.parse_string(body.get_string_from_utf8()) if ok else null
	if typeof(parsed) != TYPE_DICTIONARY or typeof(parsed.get("data")) != TYPE_DICTIONARY:
		push_warning("GraphScene: cycles request failed (result=%d code=%d)" % [result, response_code])
		_refresh_controls_status()
		return
	var ids := PackedInt32Array()
	for v: Variant in parsed["data"].get("cyclicNodeIds", []):
		ids.push_back(int(v))
	if _binary_client != null and _binary_client.has_method("set_cycle_overlay"):
		_binary_client.set_cycle_overlay(ids)
		_cycles_count = ids.size()
	else:
		push_warning("GraphScene: native library lacks set_cycle_overlay — rebuild the gdext library to use Cycles")
	_selection_dirty = true  # force one node-buffer rebuild with the overlay
	_refresh_controls_status()


# The distance between the spheres that acts: the stored one, or the layout mode's own for a 0.
func _spheres_apart() -> float:
	return PhysicsFields.acting("dagLevelDistance", _dag_level_distance, PhysicsFields.layout_modes()[_layout_mode_idx])


# Whether the hierarchy's spheres act: switched on, or asked for by the layout mode itself.
func _spheres_act() -> bool:
	return _dag_bias_on or _mode_has_spheres()


# In such a mode a stored 0 stands for the mode's own pull, so they cannot be switched off.
func _mode_has_spheres() -> bool:
	return PhysicsFields.acting("dagBiasK", 0.0, PhysicsFields.layout_modes()[_layout_mode_idx]) > 0.0


# Rest when settled: the server stops calculating a layout that has settled, until something changes.
func _request_rest_toggle() -> void:
	if _physics_pending:
		push_warning("GraphScene: physics change already in flight; ignoring")
		return
	var want_on := not _rest_when_settled
	if _put_physics_body({"autoPause": {"pauseOnEquilibrium": want_on}}):
		_physics_staged = {"_rest_when_settled": want_on}


# Hierarchy toggle: PUT dagBiasK (the table's "on" value / 0.0 off). Same one-in-flight gate and
# commit-only-on-dispatch discipline as Spread, so a busy/failed PUT never drifts
# the tracked toggle state away from what the server last received.
func _request_hierarchy_toggle() -> void:
	if _physics_pending:
		push_warning("GraphScene: physics change already in flight; ignoring")
		return
	if _mode_has_spheres():
		# The button's own strength is less than the mode's: a press would weaken them.
		_say("This layout mode keeps the spheres on; choose another to switch them off")
		return
	var want_on := not _dag_bias_on
	var k: float = PhysicsFields.on_value("dagBiasK") if want_on else 0.0
	if _put_physics_body({"dagBiasK": k}):
		_physics_staged = {"_dag_bias_on": want_on}


# Shells ±: one step of the desktop's slider from the number that acts, unrounded; commit only on dispatch.
func _request_shells(direction: int) -> void:
	if _physics_pending:
		push_warning("GraphScene: physics change already in flight; ignoring")
		return
	var d := PhysicsFields.stepped("dagLevelDistance", _spheres_apart(), direction)
	if is_equal_approx(d, _dag_level_distance):
		return  # already at the clamp rail — no redundant PUT
	if _put_physics_body({"dagLevelDistance": d}):
		_physics_staged = {"_dag_level_distance": d}


# Planes toggle: PUT planeBiasK (the table's "on" value / 0.0 off). Same one-in-flight gate and
# commit-only-on-dispatch discipline as Hierarchy, so a busy/failed PUT never drifts
# the tracked toggle state away from what the server last received.
func _request_planes_toggle() -> void:
	if _physics_pending:
		push_warning("GraphScene: physics change already in flight; ignoring")
		return
	var k: float = PhysicsFields.on_value("planeBiasK") if is_zero_approx(_plane_bias_k) else 0.0
	if _put_physics_body({"planeBiasK": k}):
		_physics_staged = {"_plane_bias_k": k}


# Plane Gap ±: one step of the desktop's slider; commit only on dispatch.
func _request_plane_gap(direction: int) -> void:
	if _physics_pending:
		push_warning("GraphScene: physics change already in flight; ignoring")
		return
	var s := PhysicsFields.stepped("planeSpacing", _plane_spacing, direction)
	if is_equal_approx(s, _plane_spacing):
		return  # already at the clamp rail — no redundant PUT
	if _put_physics_body({"planeSpacing": s}):
		_physics_staged = {"_plane_spacing": s}


# 3D ↔ Flat: toggle axisCompressionZ between full 3D (1.0) and flat discs (0.3).
func _request_flat_toggle() -> void:
	if _physics_pending:
		push_warning("GraphScene: physics change already in flight; ignoring")
		return
	var z: float = Z_COMPRESSION_FLAT if _z_compression >= Z_COMPRESSION_FULL_3D else Z_COMPRESSION_FULL_3D
	if _put_physics_body({"axisCompressionZ": z}):
		_physics_staged = {"_z_compression": z}


# Layout Mode cycle: step to the next backend LayoutMode and POST it. Uses the same
# single-in-flight gate + staging discipline as the physics writes — the tracked
# index flips only on a 2xx ack (see _on_physics_completed), so a busy/failed POST
# never drifts the HUD label away from what the server last accepted.
func _request_layout_mode_cycle() -> void:
	if _physics_pending:
		push_warning("GraphScene: physics change already in flight; ignoring")
		return
	var next_idx := (_layout_mode_idx + 1) % PhysicsFields.layout_modes().size()
	if _post_layout_mode(PhysicsFields.layout_modes()[next_idx]):
		_physics_staged = {"_layout_mode_idx": next_idx}


# POST {base}/api/layout/mode {"mode":<value>,"transitionMs":800}. Returns true only
# if the request was dispatched (gate held until _on_physics_completed). Same
# HTTPRequest + auth-header path as the physics PUT/POST helpers.
func _post_layout_mode(mode: String) -> bool:
	if _physics_http == null:
		return false
	if _physics_pending or not _gate_for_volume(_focused_volume, BackendCaps.LAYOUT_MODE, "layout modes"):
		return false
	var url := "%s/api/layout/mode" % _http_base()
	var body := JSON.stringify({"mode": mode, "transitionMs": 800})
	var err := _physics_http.request(url, _auth_headers(url, "POST", body), HTTPClient.METHOD_POST, body)
	if err != OK:
		push_warning("GraphScene: layout mode POST failed to start (%d)" % err)
		return false
	_write_takes = Refusal.EDITOR
	_physics_pending = true
	return true


# ADR-141 Phase 3 — POST {base}/api/layout/radial with a radial-shell body
# ({"mode":<dagRank|typeTier|ego>, "focusNode":<u32?>, "transitionMs":<u64>}).
# Same single-in-flight gate, auth-header path, and commit-on-2xx discipline as
# _post_layout_mode. Returns true only if the request was dispatched.
func _post_radial(body: Dictionary) -> bool:
	if _physics_http == null:
		return false
	if _physics_pending:
		push_warning("GraphScene: physics change already in flight; ignoring")
		return false
	if not _gate_for_volume(_focused_volume, BackendCaps.RADIAL, "radial shells"):
		return false
	var url := "%s/api/layout/radial" % _http_base()
	var text := JSON.stringify(body)
	var err := _physics_http.request(url, _auth_headers(url, "POST", text), HTTPClient.METHOD_POST, text)
	if err != OK:
		push_warning("GraphScene: radial POST failed to start (%d)" % err)
		return false
	_write_takes = Refusal.EDITOR
	_physics_pending = true
	return true


# Spread ±: moves the stored numbers that act in the current mode by a ratio (PhysicsFields.spread_press).
# They are staged, not committed: the tracked values flip only on a 2xx ack (see
# _on_physics_completed), so a failed PUT can't drift them off the server state.
func _request_spread(direction: int) -> void:
	if _physics_pending:
		push_warning("GraphScene: physics change already in flight; ignoring")
		return
	if is_nan(_center_gravity_k):
		_say("Spread: the server's numbers are not read yet. Try again in a moment")
		return
	var step: Dictionary = PhysicsFields.spread_press({"scalingRatio": _scaling_ratio, "repelK": _repel_k,
		"restLength": _rest_length, "centerGravityK": _center_gravity_k}, _lin_log, direction, _spread_trail)
	if step.is_empty():
		_say("Spread is at its end; nothing was changed")
		return
	if _put_physics_body(step):
		_physics_staged = {}
		for path: String in step:
			_physics_staged[SPREAD_VARS[path]] = step[path]


# Motion ±: speed, damping and temperature by a tenth of their stored ranges
# (PhysicsFields.motion_press), committed on the server's ack as Spread's are.
func _request_motion(direction: int) -> void:
	if _physics_pending:
		push_warning("GraphScene: physics change already in flight; ignoring")
		return
	if is_nan(_motion_at()) or is_nan(_temperature):
		_say("Motion: the server's numbers are not read yet. Try again in a moment")
		return
	var step: Dictionary = PhysicsFields.motion_press({"globalSpeed": _global_speed,
		"damping": _damping, "temperature": _temperature}, _adaptive_speed, direction, _motion_trail)
	if step.is_empty():
		_say("Motion is at its end; nothing was changed")
		return
	if _put_physics_body(step):
		_physics_staged = {}
		for path: String in step:
			_physics_staged[MOTION_VARS[path]] = step[path]


## Where the Motion dial stands (PhysicsFields.motion_at); NAN until the server has said.
func _motion_at() -> float:
	if is_nan(_global_speed) or is_nan(_damping):
		return NAN
	return PhysicsFields.motion_at(_adaptive_speed, _global_speed, _damping)


func _say(text: String) -> void:
	if hud != null and hud.has_method("flash_notice"):
		hud.flash_notice(text)


func _request_physics_reset() -> void:
	if _physics_pending:
		push_warning("GraphScene: physics change already in flight; ignoring")
		return
	_post_physics_reset()


# Fired when any physics request resolves (success, timeout, or failure) — reopens
# the gate so the next press can dispatch.
func _on_physics_completed(result: int, response_code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	_physics_pending = false
	var ok := result == HTTPRequest.RESULT_SUCCESS and response_code >= 200 and response_code < 300
	if ok:
		# Commit the staged values only now that the server has accepted them, so the
		# tracked state matches the backend exactly.
		for field: String in _physics_staged:
			set(field, _physics_staged[field])
		_last_write_error = ""
	else:
		_last_write_error = _describe_write_failure(result, response_code, body)
		push_warning("GraphScene: physics request failed (result=%d code=%d) — staged change discarded: %s" % [result, response_code, _last_write_error])
		if hud != null and hud.has_method("flash_notice"):
			hud.flash_notice(_last_write_error)
	# Discard staged on either outcome: on failure the member vars were never
	# touched, so the HUD stays in sync with the backend (no divergence).
	_physics_staged = {}
	_refresh_controls_status()


# Headers for a request to `url` with `method` (upper-case). The one sign-in: NIP-98 (`Nostr <b64>`) minted per request via the shared NostrAuth —
# the URL must be the exact request URL incl. query so the server's tag check
# passes. This is the same signing path hud_decisions.gd's decide POST uses. With no key of its
# own the headset sends no Authorization: there is no development sign-in in this client (ADR-2242).
## A write is signed for the text of its body, which must then be sent as it is; a read has "".
func _auth_headers(url: String, method: String, body: String) -> PackedStringArray:
	var headers := PackedStringArray()
	if _nostr_auth != null and _nostr_secret_present and _nostr_auth.has_method("nip98_header"):
		headers.push_back("Authorization: %s" % str(_nostr_auth.nip98_header(url, method, body)))
	headers.push_back("Content-Type: application/json")
	return headers


# POST {base}/api/settings/physics/reset-layout. Returns true if the request was
# dispatched (gate then held until _on_physics_completed).
func _post_physics_reset() -> bool:
	if _physics_http == null or not _gate_for_volume(_focused_volume, BackendCaps.PHYSICS_WRITE, "layout reset"):
		return false
	var url := "%s/api/settings/physics/reset-layout" % _http_base()
	var body := "{}"
	var err := _physics_http.request(url, _auth_headers(url, "POST", body), HTTPClient.METHOD_POST, body)
	if err != OK:
		push_warning("GraphScene: reset-layout POST failed to start (%d)" % err)
		return false
	_write_takes = Refusal.ADMIN
	_physics_pending = true
	return true


# Why a write to the server failed, in words for the wearer. Layout modes and shells take an
# Editor; physics settings (Spread, Hierarchy, View 3D/Flat, Planes) and Reset layout take WriteSettings, which
# an Editor lacks. VISIONCLAW_DEV_MODE=1 (ADR-2039) exists on a dev-build backend only: the prod
# profile that client hardware runs refuses it (owner decision 2026-10-02, Q1 and Q3).
func _describe_write_failure(result: int, response_code: int, body := PackedByteArray()) -> String:
	if result != HTTPRequest.RESULT_SUCCESS:
		return "Nothing changed: the server could not be reached (result %d). Check the connection, then press again." % result
	match response_code:
		401, 403:
			return "Nothing changed. " + Refusal.why(response_code, body, _nostr_secret_present, _write_takes)
		_:
			return "Nothing changed: the server answered HTTP %d. Try again in a moment." % response_code


# PUT {base}/api/settings/physics?graph=knowledge with an arbitrary physics body.
# Returns true only if the request was dispatched (gate then held until
# _on_physics_completed). Shared by Spread and the Hierarchy/View controls so they
# all honour the single-in-flight gate identically.
func _put_physics_body(body: Dictionary) -> bool:
	if _physics_http == null:
		return false
	if _physics_pending or not _gate_for_volume(_focused_volume, BackendCaps.PHYSICS_WRITE, "physics settings"):
		return false
	var url := "%s/api/settings/physics?graph=knowledge" % _http_base()
	var text := JSON.stringify(body)
	var err := _physics_http.request(url, _auth_headers(url, "PUT", text), HTTPClient.METHOD_PUT, text)
	if err != OK:
		push_warning("GraphScene: physics PUT failed to start (%d)" % err)
		return false
	_write_takes = Refusal.ADMIN
	_physics_pending = true
	return true


func _on_hud_join_requested(room_urn: String) -> void:
	if room_urn != _room_urn:
		_start.start_over()
	_room_urn = room_urn
	hud.set_room(room_urn)
	_reset_reconnect_state()
	_attempt_connect()


func _say_if_keyless() -> void:
	if Refusal.wearer_must_hear() and not _nostr_secret_present and hud != null and hud.has_method("flash_notice"):
		push_warning("GraphScene: %s" % Refusal.key_notice())
		hud.flash_notice(Refusal.key_notice(), 30.0)


# Resolve graph/presence endpoints and credentials (HeadsetConfig: the environment, else the
# headset's own settings) and open both sockets. `XR_BACKEND_WS` is the base (scheme+host+port); the two well-known
# paths are appended. Without a key the graph stream is read unsigned and the room is not
# entered: nothing is signed with a made-up identity.
func _connect_from_env() -> void:
	var base: String = _vc_base()
	connect_to_server(
		base + GRAPH_STREAM_PATH,
		base + PRESENCE_PATH,
		_env_or("XR_ROOM_URN", DEFAULT_ROOM_URN),
		_env_or("XR_DISPLAY_NAME", DEFAULT_DISPLAY_NAME),
		HeadsetConfig.nostr_secret()
	)


func _env_or(name: String, fallback: String) -> String:
	return HeadsetConfig.value(name, fallback)


# VisionClaw ws base: XR_BACKEND_WS (scheme+host+port).
func _vc_base() -> String:
	return BackendConnection.with_backend_prefix(_env_or("XR_BACKEND_WS", DEFAULT_BACKEND_WS), "visionclaw")


# Codescape ws base: XR_CODESCAPE_WS, else XR_BACKEND_WS + CODESCAPE_PATH (once).
func _cs_base() -> String:
	var explicit: String = HeadsetConfig.value("XR_CODESCAPE_WS")
	if explicit != "":
		return BackendConnection.with_backend_prefix(explicit, "codescape")
	return BackendConnection.with_backend_prefix(_env_or("XR_BACKEND_WS", DEFAULT_BACKEND_WS), "codescape")


# HTTP origin for every VisionClaw request (intervention, memory, physics, fold,
# query, …): the VisionClaw connection's base. Codescape serves none of them.
func _http_base() -> String:
	if _vc_conn != null:
		return _vc_conn.http_base()
	return BackendConnection.ws_to_http(_vc_base())


func connect_to_server(
	graph_ws_url: String,
	presence_ws_url: String,
	room_urn: String,
	display_name: String,
	nostr_secret_hex: String = ""
) -> void:
	# The graph URLs belong to the connections (BackendConnection.graph_ws_url);
	# `graph_ws_url` is kept in the signature for callers and logged once.
	print("GraphScene: graph %s, codescape %s" % [graph_ws_url, _cs_conn.graph_ws_url() if _cs_conn != null else "-"])
	_presence_ws_url = presence_ws_url
	_room_urn = room_urn
	_display_name = display_name
	_nostr_secret_hex = nostr_secret_hex
	if hud != null and hud.has_method("set_room"):
		hud.set_room(room_urn)
	_reset_reconnect_state()
	_attempt_connect()


func _reset_reconnect_state() -> void:
	_presence_replaced = false
	_room_waits = false
	_room_refused = false
	_presence_refusal = 0
	_presence_reconnect_attempts = 0
	_presence_reconnect_timer = -1.0


func _attempt_connect() -> void:
	# Initial connect (and full re-join): bring up both sockets. Reconnects are
	# per-socket via _connect_graph / _connect_presence so one socket's backoff
	# never disturbs the other.
	_connect_graph()
	_connect_presence()


func _connect_graph() -> void:
	# (Re)open both graph connections. Each tears down its own prior socket and
	# owns its own backoff from here on (BackendConnection). A socket swap emits no
	# Disconnected, so release held nodes here, while the old socket can still
	# carry the nodeDragEnd (audit D11): no node stays pinned by a dead connection.
	_release_grab()
	_clear_graph_mirror()
	for conn: Node in _conns.values():
		conn.open()


# Drop the scene's VisionClaw graph mirror (centrality, drawn ids, edge ranking,
# selection) so a reconnect never mixes stale ids with a fresh snapshot.
func _clear_graph_mirror() -> void:
	# A reconnect may land on a restarted server with a different id space:
	# stale positions/topology would mix with the fresh snapshot as orphan
	# gems and phantom edges, so drop all graph state before re-dialling. The
	# Rust store is cleared inside connect_to_url (below); clear the GDScript
	# mirror + selection here.
	_selection_dirty = true
	_node_menu.reset()
	_forget_node_names()
	# Graph-state clear: drop any two-hand manual latch so the fresh snapshot is
	# re-fitted from scratch rather than inheriting a stale manual transform.
	_manual_transform = false
	_two_hand_active = false
	_manip_session_base_scale = -1.0


func _connect_presence() -> void:
	if _presence_client == null:
		return
	# Another session, perhaps of another room: nobody from the last one is known to be here.
	_clear_avatars()
	_set_question_room("")
	_show_participants([])
	_start.interrupted()
	if _presence_client.has_method("close"):
		_presence_client.close()
	# The room is entered with a signature, so without a key it is not knocked at.
	var keyless: bool = _nostr_secret_hex.strip_edges().is_empty()
	if hud != null and hud.has_method("set_room_barred"):
		hud.set_room_barred(Refusal.key_notice() if keyless else "")
	if keyless:
		if Refusal.wearer_must_hear() and hud != null and hud.has_method("flash_notice"):
			hud.flash_notice("You cannot see others here. " + Refusal.key_notice(), PRESENCE_NOTICE_SEC)
		return
	if _presence_client.has_method("join"):
		_presence_client.join(_presence_ws_url, _room_urn, _display_name, _nostr_secret_hex)


func _physics_process(delta: float) -> void:
	# Keep the "drawn of known" readout honest as the position stream grows.
	var known_now: int = _known_nodes()
	if known_now != _last_known_nodes:
		_last_known_nodes = known_now
		if _find_last != "" and _find_due < 0.0:
			_find_due = 0.5
		_refresh_controls_status()
	# Drain network inboxes on the scene-tree thread; both clients emit their
	# signals from inside poll().
	for conn: Node in _conns.values():
		conn.poll(delta)
	if _presence_client != null and _presence_client.has_method("poll"):
		_presence_client.poll()
	_update_hands(delta)
	_update_start(delta)
	_send_own_pose()
	_share_state(delta)
	_update_lod()
	_update_presses()
	_keep_up_with_the_room()
	_update_locomotion(delta)
	_update_hud_grab()
	# A one-hand grip on a box frame moves it, on a corner handle resizes it;
	# before the two-hand gesture (which it blocks) and before the volumes tick.
	_update_box_grip(delta)
	_arbitrate_pointers()
	_update_hud_pointer()
	_update_radial_menu(delta)
	_update_hud_cue(delta)
	_update_query_count(delta)
	if _find_due >= 0.0:
		_find_due -= delta
		if _find_due < 0.0:
			_find_again()
	_update_teleport(delta)
	# Two-hand pinch moves/turns/scales the volume arrangement; it runs before the
	# volumes tick so GraphRoot follows the overlay volume in the same frame.
	_update_two_hand_manip(delta)
	# Bring-to-front eases (feature 5) land before the volumes tick.
	if _arrangement != null:
		_arrangement.tick(delta)
		_tick_portals(delta)
	# Rust owns the hunt now: one call eases all render positions toward their
	# targets and pins the grabbed node to the wand — replaces the old GDScript
	# per-node lerp over a 13k Dictionary.
	if _binary_client != null and _binary_client.has_method("hunt_grabs"):
		var hunt_ids := PackedInt32Array()
		var hunt_pos := PackedVector3Array()
		for hand: int in 2:
			if _grab_id[hand] != -1 and _grab_sent[hand]:
				hunt_ids.append(_grab_id[hand])
				hunt_pos.append(_grab_target[hand])
		_binary_client.hunt_grabs(chase_ease(delta), hunt_ids, hunt_pos)
	elif _binary_client != null and _binary_client.has_method("hunt"):
		# An older gdext without hunt_grabs echoes the first held node only.
		var first: int = 0 if _grab_id[0] != -1 and _grab_sent[0] else 1
		_binary_client.hunt(chase_ease(delta), _grab_id[first] if _grab_sent[first] else -1, _grab_target[first])
	if _cs_conn != null and _cs_conn.client != null and _cs_conn.client.has_method("hunt"):
		_cs_conn.client.hunt(chase_ease(delta), -1, Vector3.ZERO)
	# Each visible volume refits from its source's full extent (E7); this
	# replaces the old whole-graph fit. GraphRoot then follows the overlay volume.
	_tick_volumes(delta)
	_tick_splat(delta)
	# Both packs run every frame: the Rust pack plans (render_store_pack.rs) cost
	# ~1 ms for 13k nodes + 20k edges together, so the old 45 Hz alternation (from
	# when GDScript looped over the instances) is gone — it also left edge ends a
	# frame behind their nodes. The far ribbon tier is re-transformed every frame too.
	_pack_volumes()
	_tick_frame_budget(delta)
	_log_volumes(delta)
	# Work beams (ADR-140, Pillar 2 / P3) refresh every frame: the buffer is a short
	# walk of the agent registry (tens of instances), not the node/edge domain, so
	# the flowing stream stays crisp at 90 Hz.
	# Embodiment poses (and their beam anchors) are settled BEFORE the beam
	# buffer is built, so a beam always starts at the body the user sees.
	_update_agents(delta)
	_update_beam_multimesh()
	# Trigger picks across every box (features 1-3) claim the hand before the
	# Rust node drag looks at it.
	_update_volume_trigger()
	_update_interaction(delta)
	_update_hand_travel(delta)
	_update_hover_highlight()
	_update_px_per_rad(delta)
	if _hl_count > 0:
		_update_highlight_marks()
	_marks().point_out(_radial_node_id if _radial != null and _radial.visible else -1)
	_room_marks.follow(_mark_place)
	_update_selection(delta)
	_update_voice_listener()
	_tick_reconnect(delta)
	if _shim != null:
		_shim.tick(delta)
	_tick_links(delta)
	_do_a_chore(delta)


# Has the titles chosen again soon: by the next chore, so never in a step that placed the badges
# (ADR-2268).
func _retitle() -> void:
	_chores.erase(_update_proximity_labels)
	_chores.push_front(_update_proximity_labels)


# The titles, the agents' bodies and their roster are brought up to date at 4 Hz, one in a step and
# none in a step that placed the badges, so no frame pays for two of them.
func _do_a_chore(delta: float) -> void:
	_label_accum += delta
	if _label_accum >= LABEL_UPDATE_SEC:
		_label_accum -= LABEL_UPDATE_SEC
		_chores = [_update_proximity_labels, _reconcile_embodiment, _update_swarm_roster]
	# Steps so long that every one places the badges must not starve the rest.
	if not _chores.is_empty() and (not _badges_placed or delta >= BADGE_ROOM_SEC):
		_chores.pop_front().call()
	_badges_placed = false


# --- bare hands (ADR-2242; hand_input.gd) ---------------------------------------

func _build_hands() -> void:
	var origin: Node3D = get_node_or_null("XROrigin3D")
	if origin == null or left_controller == null or right_controller == null:
		return
	_hands = HandInput.new()
	_hands.name = "Hands"
	origin.add_child(_hands)
	_hands.setup([left_controller, right_controller] as Array[XRController3D])
	_hands.source_changed.connect(_on_input_source_changed)
	var xr: XRInterface = XRServer.find_interface("OpenXR")
	if xr != null and xr.has_signal("session_focussed"):
		xr.connect("session_focussed", _set_hands_focus.bind(true))
		for lost: String in ["session_visible", "session_stopping"]:
			xr.connect(lost, _set_hands_focus.bind(false))
	if xr != null and xr.has_signal("user_presence_changed"):
		xr.connect("user_presence_changed", _on_worn)


func _on_worn(worn: bool) -> void:
	_worn = worn
	_opened_unworn = false
	if not worn:
		# A headset that has been taken off holds nothing, and the room hears it now (ADR-2263).
		_release_grab()
		_end_two_hand()
		_hud_grab_controller = null
		_box_pending_ctrl = null
		if _box_grab_ctrl != null:
			_end_box_grip()
		_state_wait = 0.0
		_share_state(0.0)


# A faulty sensor may say "not worn" and never take it back. Both grips opened and then both
# closed, with the session in focus and both hands tracked, are somebody at it. That squeeze
# itself takes nothing, so a single one beside a headset that lies on the table moves nothing.
func _look_for_wearer() -> void:
	if not _hand_tracked(left_controller) or not _hand_tracked(right_controller):
		_opened_unworn = false
		return
	var l: float = left_controller.get_float("grip")
	var r: float = right_controller.get_float("grip")
	if l < GRIP_MANIP_RELEASE and r < GRIP_MANIP_RELEASE:
		_opened_unworn = true
	elif _opened_unworn and l >= GRIP_MANIP_ENGAGE and r >= GRIP_MANIP_ENGAGE:
		_worn = true


func _set_hands_focus(on: bool) -> void:
	_xr_focused = on
	if on:
		_worn = true  # a runtime need not say that it is back on
	_apply_hands_focus()


func _apply_hands_focus() -> void:
	var on: bool = _xr_focused and not _app_paused
	if _hands != null:
		_hands.set_focused(on)
	if not on:
		# The trigger can no longer be read, and a paused app runs no more frames: let go now,
		# and tell the room now, or the node stays held for everyone until the server gives up.
		_release_grab()
		_end_two_hand()
		_state_wait = 0.0
		_share_state(0.0)
	if _guide != null and not on:
		_guide.focus_lost()
	if _voice != null and not on:
		_voice.interrupt("Interrupted.")


func _build_room() -> void:
	_room = Passthrough.new()
	_room.name = "Passthrough"
	add_child(_room)
	_room.setup(self)
	if XrPrefs.get_flag(XrPrefs.KEY_PASSTHROUGH, false):
		_room.set_on(true)
	if hud != null and hud.has_method("set_passthrough"):
		hud.set_passthrough(_room.offered(), _room.on)


func _update_hands(delta: float) -> void:
	var cam: XRCamera3D = _find_xr_camera()
	if _hands == null or cam == null:
		return
	# What a finger may press. The open menu is modal, as it is for a ray.
	var panels: Array[Dictionary] = []
	if not _hands.any_hand():
		pass
	elif _radial != null and _radial.visible:
		panels.append({"node": _radial.get_node("MenuPanel"), "size": Vector2.ONE * RADIAL_QUAD})
	elif hud != null and hud.is_visible_in_tree():
		panels.append({"node": hud.get_node("HudPanel"), "size": Vector2(HUD_QUAD_W, HUD_QUAD_H)})
	_hands.step(delta, cam.transform, panels)
	if _hands.summons() and _hud_grab_controller == null:  # not out of the hand carrying it
		if _radial != null and _radial.visible:
			_radial.close()
		summon_hud()


func _on_input_source_changed(bare_hands: bool) -> void:
	if _voice != null:
		_voice.input_changed()
	if hud != null and hud.has_method("set_bare_hands"):
		hud.set_bare_hands(bare_hands)
	if bare_hands:
		_say_in_view("Point and pinch to select\nHold an open palm to your face for the panel")
	elif _hud_cue != null:
		_hud_cue.visible = false


# A bare hand's pinch at nothing moves the user: at the floor it teleports on release,
# elsewhere a sideways pull turns. Controllers keep their sticks.
func _update_hand_travel(delta: float) -> void:
	if _hands == null:
		return
	var at: Vector3 = _stick.target
	for hand: int in 2:
		var controller: XRController3D = _ctrl_at(hand)
		var free: bool = _any_grab_id() == -1 and not _two_hand_active and _box_grab_ctrl == null \
				and _hud_grab_controller == null
		if not _hands.travelling(hand):
			if free and _hands.is_hand(hand) and _press[hand].edge and _trigger_claim[hand] == "none" \
					and not _hands.travelling(1 - hand) and not _agent_in_ray(controller) \
					and not _meant_for_a_panel(controller):
				_hands.travel_begin(hand)
			continue
		if not free or not _press[hand].down or _trigger_claim[hand] != "none":
			var to: Vector3 = _landing(_hands.travel_end(hand, free and not _press[hand].down and _hand_tracked(controller)))
			if to.is_finite():
				_travel_to(to)
			continue
		var turns: int = _hands.travel_hold(hand, _find_xr_camera().transform, delta)
		if turns != 0:
			_snap_turn(turns)
		var target: Vector3 = _landing(_hands.travel_target(hand))
		if target.is_finite():
			at = target
	_show_travel_marker(at)


# A pinch near a panel was meant for it: none moves the user while the menu is open (it is
# modal), nor when the ray passes just off the panel's edge.
func _meant_for_a_panel(controller: XRController3D) -> bool:
	if _radial != null and _radial.visible:
		return true
	if hud == null or not hud.is_visible_in_tree():
		return false
	return _panel_ray_distance(controller, hud.get_node_or_null("HudPanel") as Node3D,
			HUD_QUAD_W * HUD_MISS_MARGIN, HUD_QUAD_H * HUD_MISS_MARGIN) != INF


# Whether a press along this ray could select an agent (the arbiter's wider reach).
func _agent_in_ray(controller: XRController3D) -> bool:
	return not _agent_on_ray(controller.global_position, -controller.global_transform.basis.z, AGENT_SELECT_RADIUS).is_empty()


# `at`, or nowhere (not finite) when it lies beyond the walls of the room the wearer stands in: one
# flies out of a room, and does not find oneself outside after aiming a little too high.
func _landing(at: Vector3) -> Vector3:
	if at.is_finite() and _portals != null and _portals.within_walls(_find_xr_camera().global_position) \
			and not _portals.within_walls(at):
		return Vector3.INF
	return at


# Puts the user's feet at a floor point, in the dark. Refused during a room transition.
func _travel_to(floor_point: Vector3) -> void:
	var move := func() -> void:
		var origin: Node3D = $XROrigin3D
		var step: Vector3 = floor_point - _find_xr_camera().global_position
		_teleport_active = false  # a glide under way would put the rig back
		origin.global_position += Vector3(step.x, 0.0, step.z)
	var from: Transform3D = ($XROrigin3D as Node3D).transform
	if _portals == null:
		move.call()
	elif not _portals.change_in_dark(move):
		return
	_remember_move("moving across the floor", from)


# Turns the user about their own head, `turns` steps to the right.
func _snap_turn(turns: int) -> void:
	_teleport_active = false  # a glide under way would undo the turn
	var origin: Node3D = $XROrigin3D
	var head: Vector3 = _find_xr_camera().global_position
	var about := Transform3D(Basis(Vector3.UP, deg_to_rad(-HAND_TURN_DEG * turns)), Vector3.ZERO)
	origin.global_transform = Transform3D(Basis.IDENTITY, head) * about * Transform3D(Basis.IDENTITY, -head) \
			* origin.global_transform


func _show_travel_marker(at: Vector3) -> void:
	if not at.is_finite():
		if _travel_marker != null:
			_travel_marker.visible = false
		return
	if _travel_marker == null:
		var ring := TorusMesh.new()
		ring.inner_radius = 0.20
		ring.outer_radius = 0.24
		ring.rings = 24
		ring.ring_segments = 4
		var mat := StandardMaterial3D.new()
		mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		mat.albedo_color = RAY_ACTIVE_COLOR
		ring.material = mat
		_travel_marker = MeshInstance3D.new()
		_travel_marker.name = "TravelMarker"
		_travel_marker.mesh = ring
		_travel_marker.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		add_child(_travel_marker)
	_travel_marker.global_position = at + Vector3.UP * 0.01
	_travel_marker.visible = true


# A headset running on its own (Quest) offers several display rates and starts at a low one.
# The scene steps in the physics frame, so that follows the display. A tethered headset is
# left to its runtime.
func _tune_standalone() -> void:
	if not OS.has_feature("android"):
		return
	var xr := XRServer.find_interface("OpenXR") as OpenXRInterface
	if xr == null:
		return
	xr.session_begun.connect(_apply_refresh_rate)
	xr.refresh_rate_changed.connect(func(hz: float) -> void: Engine.physics_ticks_per_second = roundi(hz))
	_apply_refresh_rate()


func _apply_refresh_rate() -> void:
	var xr := XRServer.find_interface("OpenXR") as OpenXRInterface
	var hz: float = HeadsetConfig.pick_refresh_rate(xr.get_available_display_refresh_rates())
	if hz > 0.0:
		xr.display_refresh_rate = hz
		Engine.physics_ticks_per_second = roundi(hz)


# The right thumbstick turns and teleports (stick_travel.gd), but not while a hand holds
# something: that would swing it round the user.
func _update_stick() -> void:
	# Losing the headset's focus lets the stick go too, and that must not teleport.
	# A stick pushed while pointing at the panel or the menu is not travel, as with a pinch.
	if not right_controller.get_has_tracking_data() or not _xr_focused or _app_paused or _any_grab_id() != -1 or _two_hand_active \
			or _box_grab_ctrl != null or _hud_grab_controller != null or _meant_for_a_panel(right_controller):
		_stick.hold(right_controller.get_vector2("primary"))
		return
	var done: Dictionary = _stick.step(right_controller.get_vector2("primary"),
			right_controller.global_transform, $XROrigin3D.global_position.y, RoomSize.hop_reach(_room_width_now()))
	_stick.target = _landing(_stick.target)
	if done.has("turn"):
		_snap_turn(done["turn"])
	elif done.has("go"):
		_travel_to(done["go"])


# Trackpad/stick locomotion: slide the XR rig through the graph. Either wand's
# primary axis, except a thumbstick on the right (_update_stick), drives movement in the camera's horizontal facing plane (push
# up = move the way you look, sideways = strafe). Height never changes.
func _update_locomotion(delta: float) -> void:
	var speed: float = _fly(delta)
	var cam: XRCamera3D = _find_xr_camera()
	if cam != null:
		_tunnel.step(cam, speed, RoomSize.FLIGHT_MPS, RoomSize.FLIGHT_MAX_MPS, delta)


# What travel and the veil take from the size of the room, before either is used in this step.
func _keep_up_with_the_room() -> void:
	if _hands != null:
		_hands.set_travel_reach(RoomSize.hop_reach(_room_width_now()))
	if _room != null:
		_room.reach(RoomSize.veil(_room_corner()))


# How fast it goes, metres a second.
func _fly(delta: float) -> float:
	var origin: XROrigin3D = get_node_or_null("XROrigin3D")
	var camera: XRCamera3D = _find_xr_camera()
	if origin == null or camera == null:
		return 0.0
	var move := Vector2.ZERO
	var stick: bool = right_controller != null and StickTravel.has_stick(right_controller)
	if stick:
		_update_stick()
	else:
		_stick.stop()
	for controller: XRController3D in [left_controller, right_controller]:
		# The push of a hand that is not tracked is only its last one.
		if not _hand_tracked(controller) or (stick and controller == right_controller):
			continue
		var v: Vector2 = controller.get_vector2("primary").limit_length(1.0)  # a corner is no faster
		if _axis_for_grab(_hand_of(controller), v):
			continue
		if v.length() > move.length():
			move = v
	if move.length() < LOCOMOTION_DEADZONE:
		return 0.0
	var fwd: Vector3 = -camera.global_transform.basis.z
	fwd.y = 0.0
	fwd = fwd.normalized()
	var right: Vector3 = camera.global_transform.basis.x
	right.y = 0.0
	right = right.normalized()
	var push: float = move.length()
	var speed: float = RoomSize.flight(_room_width_now(), push)
	origin.global_position += (fwd * move.y + right * move.x) * speed * delta
	return speed * push


# Move the HUD out of the camera (gaze-locked) and anchor it in the play space
# as a world-fixed, wand-movable panel.
func _reparent_hud_to_world() -> void:
	if hud == null:
		return
	var origin: XROrigin3D = get_node_or_null("XROrigin3D")
	if origin == null:
		return
	var old_parent: Node = hud.get_parent()
	if old_parent != null and old_parent != origin:
		old_parent.remove_child(hud)
		origin.add_child(hud)
	# Default: behind and to the right of the viewer (the old front-left placement
	# rotated 180 deg about the origin's vertical axis), yawed so the panel still
	# faces the play-space centre. Turn round to use it; the wand can relocate it.
	hud.transform = Transform3D(Basis(Vector3.UP, deg_to_rad(205.0)), Vector3(0.6, 1.0, 0.9))
	hud.visible = true


# How far in front of the eyes a summoned panel stands, and how far below them.
const HUD_SUMMON_M: float = 1.0
const HUD_SUMMON_DROP_M: float = 0.1
# Size and distance of a panel summoned by a bare hand. Meta puts a surface to touch 42 to 46 cm
# away; there the panel looks as large as from a metre, and a 64 px button is 32 mm high.
const HUD_TOUCH_SCALE: float = 0.46
# How near the panel's face a bare fist must close to pick it up.
const HUD_HAND_GRAB_M: float = 0.08
# How much wider and taller than itself the panel is to a pinch that would move the user.
const HUD_MISS_MARGIN: float = 1.4
# A panel centre within this angle of the view direction counts as seen.
const HUD_SEEN_DEG: float = 35.0
const HUD_CUE_SEC: float = 8.0


## Brings the HUD panel in front of the user, upright and facing them. Only ever on
## request (a long press on Menu, or an open palm held up): the panel never moves by itself.
## For bare hands it comes within a finger's reach, scaled down to look the same size.
func summon_hud() -> void:
	var cam: XRCamera3D = _find_xr_camera()
	var panel: Node3D = hud.get_node_or_null("HudPanel") as Node3D if hud != null else null
	if cam == null or panel == null:
		return
	var fwd: Vector3 = -cam.global_transform.basis.z
	fwd.y = 0.0
	if fwd.length() < 0.01:
		fwd = cam.global_transform.basis.y * Vector3(1.0, 0.0, 1.0)  # looking straight down or up
	fwd = fwd.normalized()
	_hud_grab_controller = null
	var size: float = HUD_TOUCH_SCALE if _hands != null and _hands.any_hand() else 1.0
	var at: Vector3 = cam.global_position + (fwd * HUD_SUMMON_M + Vector3.DOWN * HUD_SUMMON_DROP_M) * size
	# The quad faces its +Z, so -Z points away from the user.
	var want := Transform3D(Basis.looking_at(fwd, Vector3.UP).scaled(Vector3.ONE * size), at)
	var panel_in_hud: Transform3D = hud.global_transform.affine_inverse() * panel.global_transform
	hud.global_transform = want * panel_in_hud.orthonormalized().affine_inverse()
	hud.visible = true


# Whether the panel's front is roughly where the user is looking.
func _hud_in_view() -> bool:
	var cam: XRCamera3D = _find_xr_camera()
	var panel: Node3D = hud.get_node_or_null("HudPanel") as Node3D if hud != null else null
	if cam == null or panel == null or not hud.is_visible_in_tree():
		return false
	var to: Vector3 = (panel.global_position - cam.global_position).normalized()
	return to.dot(-cam.global_transform.basis.z) >= cos(deg_to_rad(HUD_SEEN_DEG)) \
			and to.dot(panel.global_transform.basis.z) < 0.0


# An approval counts only from a wearer who can read the whole card: the panel is before them,
# its face to them, and no node menu is drawn over it.
const DECIDE_DEG: float = 45.0


func _decision_blocked() -> String:
	if _radial != null and _radial.visible:
		return "Close the node menu before you decide."
	if _portals != null and _portals.is_transitioning():
		return "Wait until the view has changed before you decide."
	if _voice != null and _voice.card_visible():
		return "Wait until the voice card has gone before you decide."
	var cam: XRCamera3D = _find_xr_camera()
	if cam == null:
		return ""
	var card: Transform3D = (hud.get_node("HudPanel") as Node3D).global_transform
	var to: Vector3 = card.origin - card.basis.y * HUD_QUAD_H * 0.25 - cam.global_position  # the card is in the lower half
	if to.dot(card.basis.z) >= 0.0 or to.normalized().dot(-cam.global_transform.basis.z) < cos(deg_to_rad(DECIDE_DEG)):
		return "Look at the card while you decide."
	return ""


# Something the user should see has opened on the panel: tick both hands and, when the
# panel is out of view, say so in the lower part of the view until they look or it ages out.
func _cue_hud(text: String) -> void:
	_pulse(left_controller, 0.4, 0.08)
	_pulse(right_controller, 0.4, 0.08)
	if _hud_in_view():
		return
	var how: String = "Hold an open palm to your face" if _hands != null and _hands.any_hand() else "Hold Menu"
	_say_in_view("%s\n%s to bring the panel here" % [text, how], true)


# A line in the view until it ages out: low down, going once the panel is seen, or, for one
# that must be read with the panel open, high up and over the panel's upper edge.
func _say_in_view(text: String, until_seen: bool = false) -> void:
	var cam: XRCamera3D = _find_xr_camera()
	if cam == null:
		return
	if _hud_cue == null:
		_hud_cue = Label3D.new()
		_hud_cue.name = "HudCue"
		_hud_cue.pixel_size = 0.001
		_hud_cue.font_size = 40
		_hud_cue.outline_size = 10
		_hud_cue.no_depth_test = true
		_hud_cue.render_priority = 21
		_hud_cue.outline_render_priority = 20
		cam.add_child(_hud_cue)
	_hud_cue.text = text
	_hud_cue.visible = true
	_hud_cue_left = HUD_CUE_SEC
	_hud_cue_until_seen = until_seen
	_place_hud_cue()


# Never over the panel, nor over the voice card that stands on it.
func _place_hud_cue() -> void:
	if _hud_cue_until_seen or not _hud_in_view():
		_hud_cue.transform = Transform3D(Basis.IDENTITY, Vector3(0.0, -0.3 if _hud_cue_until_seen else 0.5, -1.2))
		return
	var up: float = HUD_QUAD_H * 0.5 + 0.07
	if _voice != null and _voice.card_visible():
		up += _voice.card.tall()
	_hud_cue.global_transform = (hud.get_node("HudPanel") as Node3D).global_transform \
			* Transform3D(Basis.IDENTITY.scaled(Vector3.ONE * 0.8), Vector3(0.0, up, 0.0))


func _update_hud_cue(delta: float) -> void:
	if _hud_cue == null or not _hud_cue.visible:
		return
	_hud_cue_left -= delta
	if _hud_cue_left <= 0.0 or (_hud_cue_until_seen and _hud_in_view()):
		_hud_cue.visible = false
	else:
		_place_hud_cue()


# Opens an approval case on the panel and says so.
func _show_case(case_id: String, summary: String) -> void:
	if hud != null and hud.has_method("show_case"):
		hud.show_case(case_id, summary)
		_cue_hud("An approval is waiting")


# Grab the HUD with a wand: squeeze the grip button while the wand is near the panel
# to pick it up; it then rides the controller until grip releases.
func _update_hud_grab() -> void:
	if hud == null:
		return
	if _hud_grab_controller != null:
		var grip_now: float = _ctrl_float(_hud_grab_controller, &"grip")
		if grip_now < 0.5:
			_hud_grab_controller = null
		else:
			hud.global_transform = _hud_grab_controller.global_transform * _hud_grab_offset
		return
	# While a two-hand graph gesture owns both grips, don't let a hand that drifts
	# near the panel start a HUD grab (which would abort the gesture next frame).
	# A box grip, pending or held, owns its hand and moves the box, not the panel.
	if not _worn or _two_hand_active or _box_grab_ctrl != null or _box_pending_ctrl != null:
		return
	# Measure to the VISIBLE panel, not the HUD root: HudPanel sits ~0.7 m out on
	# the root's local -Z, so a wand touching the panel is well beyond 0.4 m from
	# the root origin (grip-move was dead). Fall back to the root if the panel is
	# missing.
	var panel := hud.get_node_or_null("HudPanel") as Node3D
	var panel_pos: Vector3 = panel.global_position if panel != null else hud.global_position
	for controller: XRController3D in [left_controller, right_controller]:
		if controller == null or not controller.get_is_active():
			continue
		# Only a squeeze that begins at the panel picks it up; a closed hand passing by does not.
		if not _grip[_hand_of(controller)].edge:
			continue
		if _near_panel_to_grab(controller, panel, panel_pos):
			_hud_grab_controller = controller
			_hud_grab_offset = controller.global_transform.affine_inverse() * hud.global_transform
			_pulse(controller, 0.4, 0.05)
			break


# Whether a squeeze here picks the panel up: within 40 cm of its centre for a controller. A
# panel summoned to a bare hand hangs where both hands work, so a hand must be at its face.
func _near_panel_to_grab(controller: XRController3D, panel: Node3D, panel_pos: Vector3) -> bool:
	if panel == null or _hands == null or not _hands.is_hand(_hand_of(controller)):
		return controller.global_position.distance_to(panel_pos) < 0.4
	var local: Vector3 = panel.global_transform.affine_inverse() * controller.global_position
	var half := Vector3(HUD_QUAD_W, HUD_QUAD_H, 0.0) * 0.5
	var nearest: Vector3 = panel.global_transform * local.clamp(-half, half)
	return controller.global_position.distance_to(nearest) < HUD_HAND_GRAB_M


# Wand-ray → HUD SubViewport input forwarding. The HUD is a SubViewport rendered
# onto a quad (HudPanel), so Godot's GUI (Buttons/LineEdit) never sees VR input by
# itself. Each frame we intersect the active controller's aim ray with the panel
# quad, convert the hit to viewport pixels, and push a mouse-motion event; a press
# whose rising edge is on the panel becomes a single left click. This is THE activation path
# for every HUD button — Approve/Deny and the new control grid alike.
func _update_hud_pointer() -> void:
	# Cleared each frame; set below only if a ray is actually on the panel, so
	# _update_interaction sees a fresh answer every frame.
	_hud_pointer_controller = null
	if hud == null:
		return
	var vp := hud.get_node_or_null("HudViewport") as SubViewport
	var panel := hud.get_node_or_null("HudPanel") as Node3D
	if vp == null or panel == null:
		return
	# While the panel is being physically grabbed (grip), don't also drive the
	# cursor — moving it would spray clicks. Release any held click FIRST (at the
	# last valid spot) so the SubViewport button doesn't latch pressed.
	if _hud_grab_controller != null:
		if _hud_trigger_was_down:
			_push_hud_mouse(vp, _hud_last_px, false)
			_hud_trigger_was_down = false
		return
	# First hand in _pointer_order whose ray hits the panel wins. Skip the hand that
	# is mid node-drag: it is busy, and its crossing must not hover the buttons.
	var hit_uv := Vector2(-1.0, -1.0)
	var hit_ctrl: XRController3D = null
	for controller: XRController3D in _pointer_order("hud"):
		if not _hand_tracked(controller):
			continue
		if _grab_id[_hand_of(controller)] != -1:
			continue
		# Arbitration: this controller's ray is nearer the radial menu — it owns the
		# radial, so the HUD yields it this frame.
		if controller == _radial_owner:
			continue
		var uv := _ray_hit_hud_uv(controller, panel)
		if uv.x >= 0.0:
			hit_uv = uv
			hit_ctrl = controller
			break
	if hit_ctrl == null:
		# Ray left the panel: release a held click at the last valid position so a
		# button can't latch pressed.
		if _hud_trigger_was_down:
			_push_hud_mouse(vp, _hud_last_px, false)
			_hud_trigger_was_down = false
		return
	# Ray is on the panel: claim this controller so node-grab engagement skips it.
	_hud_pointer_controller = hit_ctrl
	var px := Vector2(hit_uv.x * float(vp.size.x), hit_uv.y * float(vp.size.y))
	_hud_last_px = px
	var motion := InputEventMouseMotion.new()
	motion.position = px
	motion.global_position = px
	vp.push_input(motion)
	var hand: int = _hand_of(hit_ctrl)
	if _hud_trigger_was_down and _trigger_claim[hand] != "hud":
		# The press ended, or the other hand now drives the panel.
		_push_hud_mouse(vp, px, false)
		_pulse(hit_ctrl, 0.3, 0.03)
		_hud_trigger_was_down = false
	if _press[hand].edge and _trigger_claim[hand] == "":
		_set_claim(hand, "hud")
		_hud_trigger_was_down = true
		_push_hud_mouse(vp, px, true)


func _push_hud_mouse(vp: SubViewport, px: Vector2, pressed: bool) -> void:
	var click := InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = pressed
	click.position = px
	click.global_position = px
	vp.push_input(click)


# Intersect a controller aim ray with the HUD quad; returns viewport UV (0..1,
# y-down) or (-1,-1) on a miss. Works in the panel's local space so the maths is
# independent of where the movable HUD currently sits.
func _ray_hit_hud_uv(controller: XRController3D, panel: Node3D) -> Vector2:
	var to_local: Transform3D = panel.global_transform.affine_inverse()
	var o: Vector3 = to_local * controller.global_position
	var d: Vector3 = (to_local.basis * (-controller.global_transform.basis.z)).normalized()
	# QuadMesh lies in the panel's local XY plane (z = 0), facing +Z.
	if absf(d.z) < 0.00001:
		return Vector2(-1.0, -1.0)
	var t: float = -o.z / d.z
	if t < 0.0 or o.z < 0.0:  # from behind, a panel is not drawn
		return Vector2(-1.0, -1.0)
	var hit: Vector3 = o + d * t
	var half_w: float = HUD_QUAD_W * 0.5
	var half_h: float = HUD_QUAD_H * 0.5
	if absf(hit.x) > half_w or absf(hit.y) > half_h:
		return Vector2(-1.0, -1.0)
	# Reach is a WORLD distance: the local param t scales with HUD scale, so compare
	# the world-space hit distance from the wand instead (scale-invariant reach).
	var hit_world: Vector3 = panel.global_transform * hit
	if controller.global_position.distance_to(hit_world) > RAY_LENGTH:
		return Vector2(-1.0, -1.0)
	# Local +x → right (u 0→1); local +y is up, viewport v is down → invert.
	var u: float = (hit.x + half_w) / HUD_QUAD_W
	var v: float = 1.0 - (hit.y + half_h) / HUD_QUAD_H
	return Vector2(u, v)


func _update_lod() -> void:
	# should_recompute() ticks a frame counter, so it must be called EXACTLY once
	# per frame. Cache the decision here for _update_agents to reuse — a second
	# call would double-tick and desynchronise both LOD passes.
	_lod_recompute = false
	if _lod_policy == null or not _lod_policy.has_method("should_recompute"):
		return
	if not _lod_policy.should_recompute():
		return
	_lod_recompute = true
	var camera: XRCamera3D = _find_xr_camera()
	if camera == null:
		return
	var cam_pos: Vector3 = camera.global_position
	for avatar_id: String in _avatars:
		var av: Node3D = _avatars[avatar_id]
		# Nobody is drawn before they have said where they are.
		if not av.is_placed():
			av.visible = false
			continue
		var dist: float = cam_pos.distance_to(av.head_position())
		av.set_lod_level(_lod_policy.classify_distance(dist))
		av.set_viewer_distance(dist)


# World metres per graph unit in GraphRoot (the overlay volume's Content scale);
# label reach, beam radius and query planes compensate for it.
var _graph_scale: float = 1.0
## The CPUs the main thread keeps to (_stay_near_the_cache); empty = it may run on any.
var _own_cpus := PackedInt32Array()
## World metres a travelling agent may stand outside its graph's box with its beam still drawn.
const BEAM_CULL_M := 3.0


# Linear-interpolated percentile (q in [0,1]) of an unsorted float array. Used to
# derive robust AABB bounds for the fit so a single outlier node can't drive the
# whole-graph rescale. Copies before sorting so caller data is untouched.
func _percentile(values: PackedFloat32Array, q: float) -> float:
	var n: int = values.size()
	if n == 0:
		return 0.0
	if n == 1:
		return values[0]
	var sorted: PackedFloat32Array = values.duplicate()
	sorted.sort()
	var rank: float = clampf(q, 0.0, 1.0) * float(n - 1)
	var lo: int = int(floor(rank))
	var hi: int = int(ceil(rank))
	if lo == hi:
		return sorted[lo]
	var frac: float = rank - float(lo)
	return lerpf(sorted[lo], sorted[hi], frac)


# --- Two-hand pinch: whole-graph scale / rotate / move -----------------------
# Ported conceptually from Graph2VR's SphereInteraction.cs. When BOTH grips are
# held — and neither hand is grabbing a node (_grab_id) nor the HUD panel
# (_hud_grab_controller) — the graph locks into a manipulation session. At
# gesture start we capture: the left→right controller vector, the hand midpoint,
# graph_root's current world transform, and a world-space pivot at the render
# AABB centre (server-space centre mapped through graph_root.global_transform).
# Each frame the graph is:
#   • scaled by (current inter-hand distance / initial), clamped to a sane band;
#   • rotated by the full-3D shortest-arc rotation between the initial and
#     current inter-hand vectors;
#   • translated by the hand-midpoint delta,
# all composed about the fixed world pivot onto the captured start transform:
#   world = T(midDelta) · T(pivot) · R · S · T(-pivot) · startXform
# The first engage latches `_manual_transform`, permanently disabling the
# adaptive auto-fit easing until a new topology / graph-state clear re-enables
# it. Accumulated rotation past ~90° re-baselines the reference frame — the same
# drift guard Graph2VR applies — so quaternion error can't build up over a long
# twist. Single-grip behaviour (HUD grab) is untouched: this only engages when
# BOTH grips are past the engage threshold and no HUD/node grab is active.
const GRIP_MANIP_ENGAGE: float = 0.7
const GRIP_MANIP_RELEASE: float = 0.5
const MANIP_DRIFT_RESET_RAD: float = 1.5707963   # ~90°
# ABSOLUTE scale band, measured against the SESSION baseline (the auto-fit scale
# captured the moment the manual latch first engages, held until the latch
# clears). Clamping the absolute scale — not a per-gesture factor — stops
# repeated 0.1× gestures from compounding the graph toward zero while auto-fit is
# off, which would leave it unreachable with no way to grow it back.
# A room has limits in metres instead (RoomSize.hand_limits), whatever its size is set to.
const MANIP_ABS_SCALE_MIN: float = 0.05          # ×session (fitted) baseline
const MANIP_ABS_SCALE_MAX: float = 50.0          # ×session (fitted) baseline
const MANIP_MIN_SPAN: float = 0.02               # hands too coincident → no axis

var _two_hand_active: bool = false
# The gesture ended while the grips were closed (_end_two_hand).
var _manip_spent: bool = false
# Permanent authority latch: while true the adaptive fit is disabled and the
# graph transform is whatever the last manual gesture left it at.
var _manual_transform: bool = false
# Reference frame captured at gesture start (re-baselined on drift reset).
var _manip_start_xform: Transform3D = Transform3D.IDENTITY
var _manip_pivot_world: Vector3 = Vector3.ZERO
var _manip_init_vec: Vector3 = Vector3.ZERO
var _manip_init_dist: float = 1.0
var _manip_init_mid: Vector3 = Vector3.ZERO
# graph_root's uniform scale at the moment the latch FIRST engaged (i.e. the
# auto-fit scale). Persists across every gesture in the session until the latch
# clears (new topology / graph-state clear); the absolute scale clamp is measured
# against this so gestures can't ratchet the graph past the reachable band.
# -1 => not yet captured this session.
var _manip_session_base_scale: float = -1.0


## The two-hand gesture may run only with both wands tracking and no node,
## HUD or box grab holding a hand, in the ring view and in a room alike.
static func two_hand_eligible(left_active: bool, right_active: bool, grabbed_id: int, hud_grab: bool, box_grab: bool) -> bool:
	return left_active and right_active and grabbed_id == -1 and not hud_grab and not box_grab


# Ends the gesture for a reason other than the hands opening. Grips that stay closed through
# it take nothing: one of them must open first.
func _end_two_hand() -> void:
	var was: bool = _two_hand_active
	_two_hand_active = false
	_manip_spent = true
	if was:
		_sync_back()


func _update_two_hand_manip(_delta: float) -> void:
	var lc := left_controller
	var rc := right_controller
	if not _xr_focused or _app_paused or not _worn or (_portals != null and _portals.is_transitioning()):
		_end_two_hand()
		if not _worn and _xr_focused and not _app_paused:
			_look_for_wearer()
		return
	if _manip_spent:
		for c: XRController3D in [lc, rc]:
			if _hand_tracked(c) and c.get_float("grip") < GRIP_MANIP_RELEASE:
				_manip_spent = false
		if _manip_spent:
			return
	# Eligible only when both wands are tracking and no competing grab owns a hand.
	# A node grab uses the trigger and the HUD grab uses a single grip; either one
	# taking a hand blocks the two-hand gesture (and vice versa).
	var eligible: bool = lc != null and rc != null and two_hand_eligible(
		_hand_tracked(lc), _hand_tracked(rc), _any_grab_id(),
		_hud_grab_controller != null, _box_grab_ctrl != null)
	if _two_hand_active:
		# End when either grip relaxes below the release threshold, a wand drops
		# out, or a grab claims a hand. Hysteresis: release < engage so a grip held
		# near the threshold can't flicker the session on and off.
		if not eligible \
				or lc.get_float("grip") < GRIP_MANIP_RELEASE \
				or rc.get_float("grip") < GRIP_MANIP_RELEASE:
			_two_hand_active = false
			_sync_back()
			return
		_apply_two_hand_manip()
		return
	if not eligible:
		return
	if lc.get_float("grip") < GRIP_MANIP_ENGAGE or rc.get_float("grip") < GRIP_MANIP_ENGAGE:
		return
	_begin_two_hand_manip()


# Lock the reference frame for a new manipulation session and take fit authority.
func _begin_two_hand_manip() -> void:
	if _arrangement == null:
		return
	var lp: Vector3 = left_controller.global_position
	var rp: Vector3 = right_controller.global_position
	var vec: Vector3 = rp - lp
	if vec.length() < MANIP_MIN_SPAN:
		return  # hands coincident: no stable axis yet, wait a frame to engage
	var start_xform: Transform3D = _arrangement.global_transform
	# Pivot = render AABB centre in server space → world through the live graph
	# transform. -1 includes every node (nothing is grabbed during a manip).
	var pivot: Vector3 = _manip_aabb_centre_world(start_xform)
	_manip_start_xform = start_xform
	_manip_pivot_world = pivot
	_manip_init_vec = vec
	_manip_init_dist = vec.length()
	_manip_init_mid = (lp + rp) * 0.5
	# Capture the session baseline ONCE, on the transition into the latched state —
	# this is the auto-fit scale. Subsequent gestures within the same session reuse
	# it, so the absolute clamp band is fixed relative to the fitted size and can't
	# drift with gesture count.
	# An entered space is measured against its own size, and leaves the ring's latch alone.
	if _entered_volume() == &"":
		if not _manual_transform or _manip_session_base_scale <= 0.0:
			_manip_session_base_scale = _uniform_scale(start_xform)
		_manual_transform = true  # permanently disable auto-fit until new topology
	_two_hand_active = true
	_pulse(left_controller, 0.4, 0.05)
	_pulse(right_controller, 0.4, 0.05)


# Recompute + apply the graph transform for the current controller poses.
func _apply_two_hand_manip() -> void:
	if _arrangement == null:
		return
	var lp: Vector3 = left_controller.global_position
	var rp: Vector3 = right_controller.global_position
	var vec: Vector3 = rp - lp
	var dist: float = vec.length()
	if dist < MANIP_MIN_SPAN or _manip_init_dist < 0.001:
		return
	# Scale: change in inter-hand distance, then clamp the ABSOLUTE resulting scale
	# to [MIN,MAX] × the SESSION baseline (not a per-gesture factor). start_scale
	# folds in any prior drift-reset bake; the resulting absolute scale is
	# start_scale × scale_factor, which we clamp and back-convert to a factor.
	var start_scale: float = _uniform_scale(_manip_start_xform)
	var scale_factor: float = dist / _manip_init_dist
	var base: float = _manip_session_base_scale if _entered_volume() == &"" else 1.0
	if start_scale > 0.0001 and base > 0.0:
		var abs_target: float = start_scale * scale_factor
		var limits: Vector2 = _portals.hand_limits() if _portals != null else Vector2.ZERO
		if limits == Vector2.ZERO:
			limits = Vector2(MANIP_ABS_SCALE_MIN, MANIP_ABS_SCALE_MAX) * base
		abs_target = clampf(abs_target, limits.x, limits.y)
		scale_factor = abs_target / start_scale
	# Full-3D shortest-arc rotation between the initial and current hand vectors.
	var rot: Quaternion = Quaternion(_manip_init_vec.normalized(), vec.normalized())
	# Translation from the hand-midpoint delta.
	var mid: Vector3 = (lp + rp) * 0.5
	var translate: Vector3 = mid - _manip_init_mid
	# Compose about the world pivot: T(translate) · T(p) · R · S · T(-p) · start.
	var p: Vector3 = _manip_pivot_world
	var rs: Basis = Basis(rot) * Basis.IDENTITY.scaled(
		Vector3(scale_factor, scale_factor, scale_factor))
	var anchored := Transform3D(rs, p - rs * p)                 # T(p)·R·S·T(-p)
	var manip := Transform3D(Basis.IDENTITY, translate) * anchored
	# Apply THIS frame's full delta first (no dropped frame). The gesture moves,
	# turns and scales the whole volume arrangement (ADR-2158); each volume's
	# own fit and the node size compensation follow from its world transform.
	_arrangement.global_transform = manip * _manip_start_xform
	if _portals != null:
		_portals.remember_by_hand()
	# Drift guard: once the accumulated twist passes ~90°, re-baseline from the
	# JUST-APPLIED transform (not the previous frame's) so no delta is lost — the
	# graph doesn't pop. init_vec := current vector, so next frame's rotation
	# starts from identity again. Graph2VR resets its frame the same way.
	if rot.get_angle() > MANIP_DRIFT_RESET_RAD:
		_manip_start_xform = _arrangement.global_transform
		_manip_init_vec = vec
		_manip_init_dist = dist
		_manip_init_mid = mid
		_manip_pivot_world = _manip_aabb_centre_world(_arrangement.global_transform)


# Centre of the volume arrangement's boxes mapped to world through `xform`
# (arrangement_aabb is in the arrangement's own frame, which `xform` scales too).
func _manip_aabb_centre_world(xform: Transform3D) -> Vector3:
	if _arrangement != null and _arrangement.has_method("arrangement_aabb"):
		var box: AABB = _arrangement.arrangement_aabb()
		if box.has_volume():
			var middle: Vector3 = box.get_center()
			return xform * (_portals.hand_pivot(middle) if _portals != null else middle)
	return xform.origin


# Uniform scale magnitude of a transform's basis. The graph is only ever scaled
# uniformly, so the x-axis length is representative (get_scale is always +ve).
func _uniform_scale(xform: Transform3D) -> float:
	return xform.basis.get_scale().x


# Client-side optimistic position hunting: the server streams authoritative
# positions as targets; each frame the rendered position eases toward its target
# so motion stays smooth between (and independent of) update ticks — the same
# pattern the desktop client uses. The grabbed node is exempt (it tracks the
# hand locally and the server echoes it back).
# Chase time constant in milliseconds: a node covers 63% of the way to its server target in this
# long, at any frame rate (lower = faster). 120 is the measured knee for the ~16 Hz per-node update
# rate of the acknowledged stream: it halves frame-to-frame jerk against 60 ms for ~0.26 units of
# lag on a ~1,400-unit graph; beyond ~160 the gain is small and the graph feels sluggish. Identical to the desktop client's default
# `tweening.responseMs`; a cross-client test pins the two values together. This replaced a fixed
# 6% per frame, which was ~180 ms at 90 FPS but ~360 ms at 45 FPS, and slower than it looked.
const CHASE_MS: float = 120.0


## The per-frame ease for `delta` seconds: 1 - exp(-dt / tau).
static func chase_ease(delta: float) -> float:
	return 1.0 - exp(-(delta * 1000.0) / CHASE_MS)


# FrameBudget pass (frame_budget_pass.gd) from what was actually drawn this frame:
# instance counts per layer, the hull mesh, the memory layer's demand, and the
# renderer's frame total for everything outside the budgeted layers.
func _tick_frame_budget(delta: float) -> void:
	if _binary_client == null:
		return
	var sum := {"gems": 0, "faded": 0, "halos": 0, "impostors": 0, "cylinders": 0, "ribbons": 0}
	var role_key := {"nodes": "gems", "faded": "faded", "halos": "halos", "impostors": "impostors", "edges": "cylinders", "ribbons": "ribbons"}
	var calls: int = 0
	var volumes := {}
	for vid: StringName in _sources:
		var src = _sources[vid]
		for role: String in role_key:
			var c: int = int(src.counts.get(role, 0))
			sum[role_key[role]] += c
			if c > 0:
				calls += 1
		var v: Node3D = _volumes.get(vid, null)
		# The volume's own frame (and handle markers) are draw calls outside the
		# node and edge instances; the extras' tier 2 ribbons reuse that call.
		if v != null and v.has_method("overhead_draw_calls"):
			calls += int(v.overhead_draw_calls())
		volumes[vid] = src.demand() if v != null and v.visible_state else {"nodes": 0, "edges": 0}
	# The splat volume's frame (and handles) are draw calls like any volume's; its splats' own
	# call is NOT counted here: the allocator reserves it (allocate_with_splats).
	if _splat != null and _splat.visible_state and _splat.has_method("overhead_draw_calls"):
		calls += int(_splat.overhead_draw_calls())
	var layers := sum.duplicate()
	var hulls: Vector2i = _parity.hull_demand() if _parity != null else Vector2i.ZERO
	layers["hulls"] = hulls.x
	layers["hull_tris_wanted"] = hulls.y
	layers["hull_tris"] = _parity.hull_triangles if _parity != null else 0
	if agent_multi != null and agent_multi.multimesh != null and agent_multi.visible and agent_multi.multimesh.instance_count > 0:
		calls += 1
	# §7.7: the link layer's call is charged here; its triangles are inside the
	# renderer's measured total, which the pass charges as outside-layer triangles.
	if _link_layer != null:
		calls += int(_link_layer.draw_calls())
	if int(layers["hulls"]) > 0:
		calls += 1
	if _hands != null:
		calls += _hands.draw_calls()
	if _hud_cue != null and _hud_cue.visible:
		calls += 2
	if _text_batch != null:
		calls += _text_batch.draw_calls()
	if _crowd != null:
		calls += _crowd.draw_calls()
	if _hl_count > 0:
		calls += 1
	if _room_marks != null and _room_marks.drawn():
		calls += 1
	layers["draw_calls"] = calls
	var measured: int = int(RenderingServer.get_rendering_info(RenderingServer.RENDERING_INFO_TOTAL_PRIMITIVES_IN_FRAME))
	var bursts_on: bool = _beat != null and bool(_beat.get("bursts_enabled"))
	if _budget.tick(delta, _binary_client, layers, _memory_cloud, measured, bursts_on, volumes) and _parity != null:
		_parity.offer_hulls(int(_budget.caps["max_hulls"]))


# Work-beam MultiMesh (ADR-140, Pillar 2 / P3): Rust packs one cylinder per active
# agent→target-node link (16 floats/instance, status code in INSTANCE_CUSTOM.a);
# GDScript does a single buffer assignment. Beam count = live working/blocked agents
# (tens, not thousands), so this runs every frame — the flowing stream stays crisp
# and the build is a short walk of the agent registry, not the node domain.
func _update_beam_multimesh() -> void:
	if agent_multi == null or agent_multi.multimesh == null or _binary_client == null:
		return
	if not _binary_client.has_method("build_beam_buffer"):
		return
	# Beam cylinder mesh radius is 0.02; fold the GraphRoot fit-scale in so the beam
	# keeps a constant world thickness as the graph is scaled by the two-hand gesture.
	var br: float = EDGE_WORLD_RADIUS / (BEAM_MESH_RADIUS * _graph_scale)
	var buf: PackedFloat32Array = _binary_client.build_beam_buffer(br)
	var mm: MultiMesh = agent_multi.multimesh
	var count: int = buf.size() / 16
	if mm.instance_count != count:
		mm.instance_count = count
	if count > 0:
		mm.buffer = buf


# Feed controller rays into the Rust interaction policy and drive the
# server-authoritative drag protocol. Idle cost is two trigger reads; the
# candidate arrays are only consulted while a trigger is live or a grab is
# in flight.
func _update_interaction(delta: float = 0.0) -> void:
	_update_aim_rays()
	if _interaction == null or _binary_client == null:
		return

	# A two-hand graph gesture owns both hands: don't let a same-frame grip+trigger
	# combination start a node grab underneath it. (An already-in-flight grab
	# blocks the gesture from engaging, so this only suppresses NEW grabs.)
	if _two_hand_active:
		return

	# Held nodes first: each hand's grab rides that hand's aim point, or is released
	# when its trigger falls. The other hand is unaffected either way.
	for hand: int in 2:
		if _grab_id[hand] == -1:
			continue
		var held_ctrl: XRController3D = _ctrl_at(hand)
		# A box easing or a room changing moves the content under a still hand.
		if _grab_locked():
			_end_grab(hand)
		elif held_ctrl != null and held_ctrl.get_is_active() and not held_ctrl.get_has_tracking_data():
			_grab_lost[hand] += delta
			if _grab_lost[hand] > GRAB_BLINK_SEC or held_ctrl.get_float("trigger") < GRAB_RELEASE:
				_end_grab(hand)
		elif _controller_trigger(held_ctrl) < GRAB_RELEASE:
			_end_grab(hand)
		else:
			_grab_lost[hand] = 0.0
			_adjust_grab_depth(hand, held_ctrl.get_vector2("primary"), delta)
			_drive_grab(hand, held_ctrl.global_position, -held_ctrl.global_transform.basis.z,
					held_ctrl.global_transform.basis, delta)

	_targeted_now = false
	for controller: XRController3D in [left_controller, right_controller]:
		if not _hand_tracked(controller):
			continue
		var hand: int = _hand_of(controller)
		# One node per hand: a hand that holds one does not evaluate a second.
		if _grab_id[hand] != -1:
			continue
		# Don't start a node grab with a controller that's pointing at the HUD —
		# that trigger pull is a button click. (Release of an already-held grab is
		# handled above and is unaffected.)
		if controller == _hud_pointer_controller:
			continue
		# Likewise a trigger pull aimed at the open radial menu is a menu click,
		# not a node grab.
		if controller == _radial_pointer_controller:
			continue
		var pinch: float = _controller_trigger(controller)
		if pinch < 0.05:
			continue
		# The volumes this press may grab in: none when it belongs to a panel, a link,
		# an agent or a volume without DRAG, or pointed into a portal.
		var cand_vols: Array[StringName] = _grab_candidate_volumes(hand)
		if cand_vols.is_empty():
			continue
		# Candidate ids + render positions come from each volume's own pack slot
		# (graph units); its drawn Content transform takes them to world, so the
		# world-space wand ray and the interaction's metre-space thresholds
		# intersect the nodes whatever the volume's scale (ring box or room).
		var merged: Array = _merge_grab_candidates(cand_vols, _grab_id[0], _grab_id[1])
		var ids: PackedInt32Array = merged[0]
		var world_positions: PackedVector3Array = merged[1]
		# A grab starts only on the press's rising edge; the rest of a held press
		# just hovers, so sweeping it over nodes catches none.
		_evaluate_ray(controller, pinch if _press[hand].edge else 0.0, cand_vols[0], ids, world_positions)
	_update_hover()
	_forget_candidates()


func _forget_candidates() -> void:
	_grab_eval_ids = PackedInt32Array()
	_grab_eval_vols = []
	_grab_eval_ends = PackedInt32Array()


# One Rust tube test for `controller` over merged candidates. Its signals fire inside the
# call and name no hand, so the hand and its first volume are recorded around it.
func _evaluate_ray(controller: XRController3D, pinch: float, vid: StringName, ids: PackedInt32Array, world: PackedVector3Array) -> void:
	_grab_eval_hand = _hand_of(controller)
	_grab_eval_vol = vid
	_reach_across_the_room()
	_interaction.evaluate_ray_sized(controller.global_position, -controller.global_transform.basis.z,
		pinch, ids, world, _grab_eval_ends, _grab_eval_radii)
	_grab_eval_hand = -1
	_grab_eval_vol = &""


# Shows what a wand points at before any trigger is pulled. One node is hovered at a
# time: a hand that is squeezing, or holding a node, has it; else the right hand, then
# the left. Any drawn volume counts, draggable or not. The candidates are merged once.
# At 13,000 nodes this takes about 1.5 ms, so it runs on one frame in HOVER_EVERY; the
# hover highlight outlives the gap (HighlightWriter.HOVER_HOLD_MS).
func _update_hover() -> void:
	_hover_tick = (_hover_tick + 1) % HOVER_EVERY
	if _hover_tick != 0 or _targeted_now or _any_grab_id() != -1 or _grab_locked():
		return
	var merged: Array = []
	for controller: XRController3D in [right_controller, left_controller]:
		if not _hand_tracked(controller) or _controller_trigger(controller) >= 0.05:
			continue
		if _trigger_claim[_hand_of(controller)] != "" or _ray_on_panel(controller):
			continue
		if merged.is_empty():
			var vols: Array[StringName] = []
			var entered: StringName = _entered_volume()
			for vid: StringName in VOLUME_ORDER:
				if grab_volume_allowed(vid, entered, _merged_guest()):
					vols.append(vid)
			if vols.is_empty():
				return
			merged = _merge_grab_candidates(vols, -1, -1)
		_hovering = true
		_evaluate_ray(controller, 0.0, &"", merged[0], merged[1])
		_hovering = false
		if _targeted_now:
			return


# The entered volume's id, or &"" in ring view.
func _entered_volume() -> StringName:
	return _portals.entered_id() if _portals != null else &""


# A room transition dims and snaps the content, and an arrangement ease (the first
# entry from the ring eases the boxes over EASE_SEC with no dim, a bring-to-front
# eases two) scales or moves a Content transform under the hand: no grab starts
# through either, because the grab depth is measured at the old transform and each
# drive would slide the node across server space (ADR-2172 F4).
func _grab_locked() -> bool:
	if not _worn:
		return true  # ADR-2263: a headset that is taken off takes nothing up
	# A glide to a node carries the hand, and a held node with it.
	if _teleport_active or (_portals != null and _portals.is_transitioning()):
		return true
	return _arrangement != null and _arrangement.is_easing()


# The volumes the hand's current trigger press may start a grab in. A press
# that claimed a node or frame grabs in that volume only; a link, HUD or a
# volume without DRAG grabs nowhere; an unclaimed press (the Rust tube decides)
# may catch a node in any draggable volume of the entered space, or of the ring.
func _grab_candidate_volumes(hand: int) -> Array[StringName]:
	var out: Array[StringName] = []
	var kind: String = _trigger_claim[hand]
	var cv: StringName = _trigger_claim_vol[hand]
	if claim_blocks_drag(kind, cv, OVERLAY_VOLUME) or _grab_locked():
		return out
	var entered: StringName = _entered_volume()
	if (kind == "node" or kind == "frame") and cv != &"":
		if grab_volume_allowed(cv, entered, _merged_guest()) and volume_serves_drag(cv):
			out.append(cv)
		return out
	for vid: StringName in VOLUME_ORDER:
		if grab_volume_allowed(vid, entered, _merged_guest()) and volume_serves_drag(vid):
			out.append(vid)
	return out


# Every candidate the hand's press may catch, merged across `vols`: [ids, world
# positions]. Each volume's drawn ids and graph-unit positions come from its own pack
# slot (empty when it is hidden, closed or offline: its slot would be stale), and its
# Content transform, hoisted once per volume, takes them to world so the world-space
# wand ray and the interaction's metre-space thresholds intersect the nodes whatever
# the volume's scale (ring box or room). `held_a` / `held_b` (the ids the hands hold,
# -1 for none) are dropped by id: the other hand's node must never shadow a free
# neighbour in the Rust tube. Runs every physics frame per pressed hand at up to ~13k
# candidates, so nothing here loops over nodes in script: the transform is one native
# `Transform3D * PackedVector3Array`, a held id is found and removed natively, and the
# runs are appended whole. The volume of each run is kept as an end offset for
# _grab_volume_of (no per-node map). ADR-2172 F2: 8 ms -> ~0.2 ms per hand at 13k.
func _merge_grab_candidates(vols: Array[StringName], held_a: int, held_b: int) -> Array:
	var ids := PackedInt32Array()
	var world := PackedVector3Array()
	_grab_eval_vols = []
	_grab_eval_ends = PackedInt32Array()
	_grab_eval_radii = PackedFloat32Array()
	for vid: StringName in vols:
		var v: Node3D = _volumes.get(vid, null)
		var src = _sources.get(vid, null)
		if v == null or src == null or not VolumePicker.pickable(v, src):
			continue
		var cand: Array = VolumePicker.candidates(src)
		var rids: PackedInt32Array = cand[0]
		var rpos: PackedVector3Array = cand[1]
		if rids.size() != rpos.size():
			var n: int = mini(rids.size(), rpos.size())
			rids = rids.slice(0, n)
			rpos = rpos.slice(0, n)
		if rids.is_empty():
			continue
		v.world_from_content(Vector3.ZERO)  # builds the volume (and its Content) if it has not yet
		rpos = _content_xf(vid) * rpos
		for held: int in [held_a, held_b]:
			var at: int = rids.find(held) if held >= 0 else -1
			if at >= 0:
				rids.remove_at(at)  # the other hand holds it
				rpos.remove_at(at)
		ids.append_array(rids)
		world.append_array(rpos)
		_grab_eval_vols.append(vid)
		_grab_eval_ends.append(ids.size())
		_grab_eval_radii.append(_node_radius(vid) + GRAB_TUBE_MARGIN_M)
	_grab_eval_ids = ids
	return [ids, world]


# The volume the merged candidate `node_id` was drawn in, or the evaluating volume
# when it is not in the merged array (a direct call, or an id the tube caught alone).
# Inside an interaction signal the hit's own index decides: two connections may use the
# same id for different nodes, so the first match by id can be in the wrong box.
func _grab_volume_of(node_id: int) -> StringName:
	var idx: int = _interaction.hit_index() if _interaction != null and _interaction.has_method("hit_index") else -1
	if idx < 0 or idx >= _grab_eval_ids.size() or _grab_eval_ids[idx] != node_id:
		idx = _grab_eval_ids.find(node_id)
	if idx >= 0:
		for k: int in _grab_eval_ends.size():
			if idx < _grab_eval_ends[k]:
				return _grab_eval_vols[k]
	return _grab_eval_vol if _grab_eval_vol != &"" else OVERLAY_VOLUME


# The drawn Content transform of a volume (graph units → world); the hand-to-server
# conversion of a drag inverts it. Mirrors SpatialVolume._content_world.
func _content_xf(vid: StringName) -> Transform3D:
	var v: Node3D = _volumes.get(vid, null)
	if v == null:
		return Transform3D.IDENTITY
	var c: Node3D = v.content
	if c == null:
		return v.global_transform if v.is_inside_tree() else v.transform
	return c.global_transform if c.is_inside_tree() else v.transform * c.transform


## Starts `hand`'s grab of node `node_id` in volume `vid`: records the hand's
## state, selects the node, and sends nodeDragStart on that volume's connection.
## `hand_pos` is the controller's world position (grab depth is measured from
## it); `hand_basis` (the controller's global basis) lets the drive hold the node
## at the same hand-local offset it was caught at, so an off-axis catch does not snap
## it onto the ray. False and no state change when the grab is refused: the hand already
## holds a node, the other hand holds this one, the volume's connection has no
## DRAG (codescape), the volume is a portal of the entered space, or a room
## transition is in flight.
## With `defer` (a trigger press) the server is told only once the hand means it.
func _begin_grab(hand: int, vid: StringName, node_id: int, hand_pos: Vector3, hand_basis: Variant = null,
		defer: bool = false) -> bool:
	if hand < 0 or hand > 1 or node_id < 0 or _grab_id[hand] != -1 or _is_held(node_id):
		return false
	if not volume_serves_drag(vid) or not grab_volume_allowed(vid, _entered_volume(), _merged_guest()) or _grab_locked():
		return false
	# A box being moved or resized would carry the node with it.
	if vid == _box_grab_vid:
		return false
	var conn: Node = _conn_for_volume(vid)
	if conn == null or _refuse_held_by_another(hand, vid, node_id):
		return false
	_grab_id[hand] = node_id
	_grab_vol[hand] = vid
	_sync_grab_exclusion(vid)
	print("GraphScene DEBUG: node_grabbed hand=%d volume=%s id=%d" % [hand, vid, node_id])
	# The held node is the selection (UX feature 2): the Rust tube may catch a
	# node the volume picker's cone missed, or a different one.
	select_volume_node(vid, StringName(VOLUME_BINDINGS[vid]["conn"]), node_id)
	# Node render position lives in the connection's Rust store.
	var pos: Vector3 = Vector3.ZERO
	if conn.client != null and conn.client.has_method("node_position"):
		pos = conn.client.node_position(node_id)
	_grab_target[hand] = pos
	# Remember how far along the ray the node was so the drag preserves depth.
	var node_world: Vector3 = _content_xf(vid) * pos
	var furthest: float = RoomSize.hold_reach(_room_corner())
	_grab_dist[hand] = clampf(hand_pos.distance_to(node_world), GRAB_MIN_M, furthest)
	_grab_lateral[hand] = Vector3.ZERO
	if hand_basis is Basis:
		# The catch offset in the hand's own frame: depth along -Z, lateral in x / y.
		var local: Vector3 = (hand_basis as Basis).orthonormalized().inverse() * (node_world - hand_pos)
		_grab_lateral[hand] = Vector3(local.x, local.y, 0.0)
		_grab_dist[hand] = clampf(-local.z, GRAB_MIN_M, furthest)
	_grab_from[hand] = node_world
	if hand_basis is Basis:  # where the hand has it now, which a clamped depth moves
		_grab_from[hand] = hand_pos + (hand_basis as Basis).orthonormalized() \
				* (_grab_lateral[hand] + Vector3(0.0, 0.0, -_grab_dist[hand]))
	_grab_sent[hand] = not defer
	_grab_age[hand] = 0.0
	_grab_lost[hand] = 0.0
	if not defer:
		conn.send_drag_start(node_id, pos)
	_pulse(_ctrl_at(hand), 0.6, 0.08)
	return true


# Two people carrying one node fight over it, and the second takes it from the first. The
# room says who holds what (ADR-2260); theirs is left with them. The wearer's own desk is nobody else.
func _refuse_held_by_another(hand: int, vid: StringName, node_id: int) -> bool:
	if _room_marks == null or not _shares_ids(vid):
		return false
	var own: String = _own_did()
	for mark: Dictionary in _room_marks.marks:
		if mark["held"] and mark["node"] == node_id and mark["did"] != own:
			_say_in_view("%s is moving this node" % mark["name"])
			_pulse(_ctrl_at(hand), 0.2, 0.15)
			return true
	return false


# The primary axis is a pad on Vive and a stick on Touch. Keep the other wand free.
func _axis_for_grab(hand: int, axis: Vector2) -> bool:
	var held: bool = _grab_id[hand] != -1
	if held or axis.length() < LOCOMOTION_DEADZONE:
		_depth_input[hand] = held and axis.length() >= LOCOMOTION_DEADZONE
	return held or _depth_input[hand]


func _adjust_grab_depth(hand: int, axis: Vector2, delta: float) -> void:
	if not _axis_for_grab(hand, axis) or _grab_id[hand] == -1 or not _xr_focused or _app_paused:
		return
	if absf(axis.y) < LOCOMOTION_DEADZONE or absf(axis.y) < absf(axis.x):
		return
	var push := clampf(axis.y, -1.0, 1.0)
	var speed := RoomSize.flight(_room_width_now(), absf(push))
	_grab_dist[hand] = clampf(_grab_dist[hand] + push * speed * delta, GRAB_MIN_M, RoomSize.hold_reach(_room_corner()))


## One frame of `hand`'s held node: keeps it at the depth it was grabbed at (rides
## the ray) rather than snapping it in front of the wand. World → server through
## the inverse of the held volume's Content transform, because the store works in
## content-local space. The Rust hunt pins the node to `_grab_target[hand]` each
## frame (optimistic echo); the update goes to that volume's connection.
func _drive_grab(hand: int, ray_origin: Vector3, ray_dir: Vector3, hand_basis: Variant = null,
		delta: float = 0.0) -> void:
	var node_id: int = _grab_id[hand]
	if node_id == -1:
		return
	var vid: StringName = _grab_vol[hand]
	var hand_world: Vector3 = ray_origin + ray_dir * float(_grab_dist[hand])
	if hand_basis is Basis:
		hand_world += (hand_basis as Basis).orthonormalized() * (_grab_lateral[hand] as Vector3)
	var conn: Node = _conn_for_volume(vid)
	if not _grab_sent[hand]:
		_grab_age[hand] += delta
		var slop: float = maxf(DRAG_SLOP_M, _grab_dist[hand] * tan(deg_to_rad(DRAG_SLOP_DEG)))
		if _grab_age[hand] < DRAG_ARM_SEC and hand_world.distance_to(_grab_from[hand]) < slop:
			return
		if _refuse_held_by_another(hand, vid, node_id):
			_end_grab(hand, false)
			return
		if conn != null:
			var from: Vector3 = _grab_target[hand]  # as pressed, unless the store has it newer
			if conn.client != null and conn.client.has_method("node_position"):
				from = conn.client.node_position(node_id)
			conn.send_drag_start(node_id, from)
		_grab_sent[hand] = true
	var hand_server: Vector3 = _content_xf(vid).affine_inverse() * hand_world
	_grab_target[hand] = hand_server
	if conn != null:
		conn.send_drag_update(node_id, hand_server)


## Ends `hand`'s grab: nodeDragEnd on the held volume's connection, a release
## pulse, and the hand's state cleared. Nothing is recorded in `_node_menu.pinned`: the
## server unpins on release, so the node rejoins the simulation (a pin is
## asked for in the node's menu). The other hand's grab is untouched.
func _end_grab(hand: int, pulse: bool = true) -> void:
	var node_id: int = _grab_id[hand]
	if node_id == -1:
		return
	var vid: StringName = _grab_vol[hand]
	var conn: Node = _conn_for_volume(vid)
	if conn != null and _grab_sent[hand]:
		conn.send_drag_end(node_id)
	if pulse:
		_pulse(_ctrl_at(hand), 0.3, 0.05)
	_grab_id[hand] = -1
	_grab_vol[hand] = &""
	_grab_dist[hand] = 1.0
	_grab_lateral[hand] = Vector3.ZERO
	_grab_target[hand] = Vector3.ZERO
	_grab_sent[hand] = true
	# After the state is cleared, so the other hand's node (if it is in the same
	# volume) stays excluded and this one rejoins the fit.
	_sync_grab_exclusion(vid)


func _controller_trigger(controller: XRController3D) -> float:
	if not _hand_tracked(controller):
		return 0.0
	return controller.get_float("trigger")


# Desktop-parity laser pointers. A thin emissive beam is parented to each wand,
# extending down the aim pose's -Z (the same ray fed to the Rust interaction
# policy). Created once, then shown only while the controller is tracking and
# tinted green as the trigger engages so the user sees the selection ray.
const RAY_LENGTH: float = 5.0
const RAY_IDLE_COLOR := Color(0.35, 0.7, 1.0)   # cyan when tracking, idle
const RAY_ACTIVE_COLOR := Color(0.3, 1.0, 0.4)  # green as the trigger pulls


## Render priority of the selection marks: above the depth-ignoring memory
## route (10), below the HUD and menus (20). Mirrors memory_route.rs
## HELD_RENDER_PRIORITY (pinned by a Rust test).
const HELD_RENDER_PRIORITY := 15


# The aim ray of each side in use (held_view.gd draws it).
func _update_aim_rays() -> void:
	if _hands == null:
		return
	for hand: int in 2:
		var controller: XRController3D = _ctrl_at(hand)
		var on: bool = _hand_tracked(controller) and _hands.shows_ray(hand)
		_hands.set_ray(hand, RAY_LENGTH if on else 0.0,
			RAY_ACTIVE_COLOR if on and _controller_trigger(controller) > 0.05 else RAY_IDLE_COLOR)


func _pulse(controller: XRController3D, amplitude: float, duration_sec: float) -> void:
	if not _haptics_on or (_hands != null and controller != null and _hands.is_hand(_hand_of(controller))):
		return
	if controller != null and controller.get_is_active():
		controller.trigger_haptic_pulse("haptic", 0.0, amplitude, duration_sec, 0.0)


func _update_voice_listener() -> void:
	if _voice_router == null or not _voice_router.has_method("update_listener"):
		return
	var camera: XRCamera3D = _find_xr_camera()
	if camera == null:
		return
	var cam_pos: Vector3 = camera.global_position
	var cam_fwd: Vector3 = -camera.global_transform.basis.z
	var cam_up: Vector3 = camera.global_transform.basis.y
	_voice_router.update_listener(cam_pos, cam_fwd, cam_up)


# --- Agent embodiment (M3) + selection (M4) ---------------------------------

## Spawn a geometric agent embodiment. Distinct from a human presence peer: an
## agent is a utility actor placed on the proxemics arc, keyed by did:nostr.
func spawn_agent(agent_id: String, display_name: String, did: String, verified: bool) -> void:
	if _agents.has(agent_id):
		return
	var template: PackedScene = load(AGENT_TEMPLATE_PATH)
	if template == null:
		push_warning("AgentAvatar template missing")
		return
	var agent: Node3D = template.instantiate()
	agent_spawner.add_child(agent)
	var handle: int = _next_handle
	_next_handle += 1
	agent.set_meta("agent_id", agent_id)
	agent.set_meta("handle", handle)
	agent.set_meta("did", did)
	agent.set_meta("display_name", display_name)
	agent.set_meta("layer", CONVERSATION_LAYER)
	if agent.has_method("set_avatar_identity"):
		agent.set_avatar_identity(display_name, did, verified)
	_agents[agent_id] = agent
	_agent_by_handle[handle] = agent_id
	_agent_order.append(agent_id)
	if _selection != null and _selection.has_method("register_identity"):
		_selection.register_identity(handle, did)
	_last_solve_count = -1  # force an arc re-solve on the next frame
	_resolve_agent_arc()


func despawn_agent(agent_id: String) -> void:
	if not _agents.has(agent_id):
		return
	var agent: Node3D = _agents[agent_id]
	var handle: int = agent.get_meta("handle", 0)
	_agent_by_handle.erase(handle)
	_agents.erase(agent_id)
	clear_agent_case(agent_id)
	var idx: int = _agent_order.find(agent_id)
	if idx != -1:
		_agent_order.remove_at(idx)
	_choreo.remove_agent(agent_id)
	agent.queue_free()
	_last_solve_count = -1
	_resolve_agent_arc()


## An agent raised a broker case awaiting the operator's approval. Drives the
## agent's own state (saturated colour + attention motion) and, if selected,
## the HUD intervention panel.
func set_agent_case(agent_id: String, case_id: String, summary: String) -> void:
	if not _agents.has(agent_id):
		return
	_agent_cases[agent_id] = {"case_id": case_id, "summary": summary}
	var agent: Node3D = _agents[agent_id]
	if agent.has_method("apply_signal"):
		agent.apply_signal(agent_avatar_signal_approval_requested())
	if hud != null and hud.has_method("list_case"):
		hud.list_case(case_id, summary)


func clear_agent_case(agent_id: String) -> void:
	if not _agent_cases.has(agent_id):
		return
	var case_id: String = str(_agent_cases[agent_id]["case_id"])
	_agent_cases.erase(agent_id)
	if hud != null and hud.has_method("forget_case"):
		hud.forget_case(case_id)
	if _agents.has(agent_id):
		var agent: Node3D = _agents[agent_id]
		if agent.has_method("apply_signal"):
			agent.apply_signal(agent_avatar_signal_approval_granted())


static func agent_avatar_signal_approval_requested() -> int:
	return 2  # AgentSignal::ApprovalRequested (avatar_state.rs:418)


static func agent_avatar_signal_approval_granted() -> int:
	return 3  # AgentSignal::ApprovalGranted


# Place agents on a forward arc in the social band via the Rust proxemics solver
# (Hall's zones, ±60°, 1.5–2.5 m). Re-solve only on a membership or user-pose
# change (the solver's own gate keeps it off the per-frame path).
func _resolve_agent_arc() -> void:
	if _proxemics == null or _agent_order.is_empty():
		return
	var camera: XRCamera3D = _find_xr_camera()
	var user_pos: Vector3 = camera.global_position if camera != null else Vector3.ZERO
	var user_fwd: Vector3 = -camera.global_transform.basis.z if camera != null else Vector3.FORWARD
	var count: int = _agent_order.size()

	if count == _last_solve_count and _proxemics.has_method("should_resolve"):
		if not _proxemics.should_resolve(
			_last_solve_pos, _last_solve_forward, _last_solve_count,
			user_pos, user_fwd, count
		):
			return

	var positions: PackedVector3Array = _proxemics.solve(user_pos, user_fwd, count)
	for i: int in range(mini(positions.size(), count)):
		var agent_id: String = _agent_order[i]
		if _agents.has(agent_id):
			(_agents[agent_id] as Node3D).global_position = positions[i]
	_last_solve_pos = user_pos
	_last_solve_forward = user_fwd
	_last_solve_count = count


# The roster of the Agents place (ADR-140, Pillar 4 / P5). Built from the Rust agent registry
# (#[func]s agent_ids/agent_status/agent_target_node/agent_task) and pushed to the
# HUD at the ~4 Hz label cadence, but only when the roster actually changed (a cheap
# signature diff avoids rebuilding the row UI every tick). Agent wire ids ARE node
# ids, so each row's tap → "teleport:<id>" reuses the existing node-teleport glide.
var _swarm_sig: String = ""

# ── Work-layer embodiment (ADR-140 work layer; embodiment plan §2.6) ──────────
# Every agent in the Rust registry (fed by 0x23 AGENT_ACTION frames — live or
# synthetic) is embodied with the AgentAvatar template, keyed by its wire id.
# Exactly ONE writer owns an embodiment's position and alpha: _choreo (the
# presentation state machine in agent_choreography.gd). The proxemics arc only
# ever places conversation-layer avatars (spawn_agent, keyed by did:nostr).
# Server owns WHICH node / status / task; the client owns WHERE in the room.
const AgentChoreography := preload("res://scripts/agent_choreography.gd")
const AgentEffects := preload("res://scripts/agent_effects.gd")
# WP3/WP5/WP8: beat clock, memory_flash bursts and attention heat (beat_pulse.gd
# owns the behaviour; the hooks here only create it and route frames/intents).
const BeatPulseScript := preload("res://scripts/beat_pulse.gd")
const AgentRole := preload("res://scripts/agent_role.gd")
const WORK_LAYER := "work"
const CONVERSATION_LAYER := "conversation"
const RIM_SLOTS: int = 8             # rest slots on the drift ring around the centroid
## ADR-2135: the layout is always separated, so work agents rest at the
## triangle's centroid plus their activity drift, spread on a small ring so they
## do not stack.
const DRIFT_REST_SPREAD_M: float = 0.18

var _choreo: RefCounted = AgentChoreography.new()
var _effects: Node3D = null
var _beat: Node = null
var _demo_http: HTTPRequest = null   # POST /api/agents/demo (the shared demo; ADR-2142)
var _demo_pending: bool = false      # one demo request in flight at a time
var _embodied: Dictionary = {}       # wire id (int) -> scene id (String)
var _selected_agent_id: String = ""  # last agent the arbiter resolved (caption stays up)
var _rim_slot_cursor: int = 0
var _anchor_ids := PackedInt32Array()
var _anchor_pos := PackedVector3Array()
var _reduced_motion: bool = true     # comfort default (matches agent_avatar.gd)


func _update_swarm_roster() -> void:
	if hud == null or not hud.has_method("set_swarm_roster"):
		return
	if _binary_client == null or not _binary_client.has_method("agent_ids"):
		return
	var ids: PackedInt32Array = _binary_client.agent_ids()
	var rows: Array = []
	var sig := PackedStringArray()
	for id: int in ids:
		var target_id: int = _binary_client.agent_target_node(id)
		var target_label: String = ""
		if target_id >= 0:
			target_label = _binary_client.label_of(target_id)
		var status: int = _binary_client.agent_status(id)
		var task: String = _binary_client.agent_task(id)
		var name_s: String = _work_agent_name(id)
		rows.append({
			"id": id,
			"name": name_s,
			"status": status,
			"target": target_label,
			"task": task,
		})
		# Name is in the signature so a late-arriving label refreshes its row.
		sig.append("%d:%s:%d:%s:%s" % [id, name_s, status, target_label, task])
	var joined := "|".join(sig)
	if joined == _swarm_sig:
		return
	_swarm_sig = joined
	hud.set_swarm_roster(rows)


# Role names of the shared demo's six agents (reserved ids 0xD001..0xD006), the same labels the
# server's director uses. The registry has no label for them, so the scene names them here.
const DEMO_ROLE_NAMES: Dictionary = {
	0xD001: "Architect", 0xD002: "Analyst", 0xD003: "Coder",
	0xD004: "Reviewer", 0xD005: "Tester", 0xD006: "Optimizer",
}


## The role name for a shared-demo agent id (class and agent flag bits ignored), else "".
static func demo_role_name(wire_id: int) -> String:
	return String(DEMO_ROLE_NAMES.get(wire_id & 0x03FFFFFF, ""))


# Display name for a registry agent: its wire label, else the shared demo's role name for a
# reserved id (which the registry has no label for), else a plain id.
func _work_agent_name(wire_id: int) -> String:
	if _binary_client != null and _binary_client.has_method("label_of"):
		var s: String = String(_binary_client.label_of(wire_id))
		if s.length() > 0:
			return s
	var role_name: String = demo_role_name(wire_id)
	if role_name.length() > 0:
		return role_name
	return "agent %d" % wire_id


## The agents this wearer was sent and that are here: {id: wire id, label}.
func work_agents() -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	for wire_id: int in _embodied:
		out.append({"id": wire_id, "label": _work_agent_name(wire_id)})
	return out


## The wire id of the agent the wearer selected, or -1.
func selected_work_agent() -> int:
	var found: Variant = _embodied.find_key(_selected_agent_id)
	return found if found != null else -1


func _scene_id_for(wire_id: int) -> String:
	return "agent_%d" % wire_id


func _server_to_world(p: Vector3) -> Vector3:
	return graph_root.to_global(p) if graph_root != null else p


func _graph_centre_world() -> Vector3:
	var v: Node3D = _volumes.get(OVERLAY_VOLUME, null)
	return v.global_position if v != null and v.is_inside_tree() else GRAPH_ANCHOR


## The overlay volume's box (metres, its own frame) and its global scale: the scene
## edge a finished agent runs out to is half the box's smallest extent (the inscribed sphere) in world metres
## (SpatialVolume.edge_radius). Zeros when the volume is not in the tree, which the
## choreography reads as "edge unknown".
func _overlay_box() -> Vector3:
	var v: Node3D = _volumes.get(OVERLAY_VOLUME, null)
	return v.bounds if v != null and v.is_inside_tree() else Vector3.ZERO


func _overlay_world_scale() -> float:
	var v: Node3D = _volumes.get(OVERLAY_VOLUME, null)
	return v.global_transform.basis.get_scale().x if v != null and v.is_inside_tree() else 0.0


# What the agents do is not known without the connection: none stays named, at work or waiting for
# its user. Dialling again empties the registry anyway, and the server names them all within 5 s.
func _forget_agents() -> void:
	if _binary_client == null or not _binary_client.has_method("retire_agents"):
		return
	_binary_client.retire_agents(_binary_client.agent_ids())
	_reconcile_embodiment()
	_update_swarm_roster()


# ~4 Hz: mirror the registry into embodiments. New ids materialise at a rim
# slot, vanished ids (retired demo agents, or a cleared store) despawn, and
# every embodied agent's registry view is handed to the choreography.
func _reconcile_embodiment() -> void:
	if _binary_client == null or not _binary_client.has_method("agent_ids") or graph_root == null:
		return
	_refresh_reduced_motion()
	var ids: PackedInt32Array = _binary_client.agent_ids()
	var seen: Dictionary = {}
	for id: int in ids:
		var sid: String = _scene_id_for(id)
		seen[id] = true
		if not _embodied.has(id):
			_spawn_work_agent(id, sid)
		if not _agents.has(sid):
			continue
		var status: int = _binary_client.agent_status(id)
		var target: int = _binary_client.agent_target_node(id)
		var has_target: bool = target >= 0
		var target_world: Vector3 = _server_to_world(_binary_client.node_position(target)) if has_target else Vector3.ZERO
		_choreo.update_registry(sid, status, has_target, target, target_world)
		var agent: Node3D = _agents[sid]
		var task: String = String(_binary_client.agent_task(id))
		if agent.has_method("set_task_caption"):
			agent.set_task_caption(task)
		# A live agent whose name carried no role may reveal it in its task line.
		if status != AgentChoreography.ST_NO_WORD and agent.has_method("role") and agent.role() == "generic" and agent.has_method("set_role"):
			var inferred: String = AgentRole.infer(String(agent.get_meta("display_name", "")), task)
			if inferred != "generic":
				agent.set_role(inferred)
	for id: int in _embodied.keys():
		if not seen.has(id):
			_despawn_work_agent(id)
	_apply_drift_rest_slots()


# ADR-2135: the agents' domain is the centre of the always-separated knowledge /
# ontology / memory triangle. Each work agent's rest slot is the centroid (server
# origin) plus its activity drift, which leans it towards the graphs it has been
# working on and decays home when it is idle. The choreography stays the only
# pose writer (Invariant 8): this only moves the rest slot it relaxes onto.
func _apply_drift_rest_slots() -> void:
	if _choreo == null or _binary_client == null or not _binary_client.has_method("agent_drift_offset"):
		return
	_binary_client.step_agent_drift()
	for id: int in _embodied.keys():
		var sid: String = _embodied[id]
		if not _agents.has(sid):
			continue
		_choreo.set_rim_slot(sid, _drift_rest_slot(id, int(_agents[sid].get_meta("rim_index", 0))))


## Rest slot of agent `wire_id` in the separated layout: the centroid (server
## origin) plus its drift, on a small ring by slot index `k`.
func _drift_rest_slot(wire_id: int, k: int) -> Vector3:
	var offset: Vector3 = Vector3.ZERO
	if _binary_client != null and _binary_client.has_method("agent_drift_offset"):
		offset = _binary_client.agent_drift_offset(wire_id)
	var spread: Vector3 = Vector3.FORWARD.rotated(Vector3.UP, TAU * float(k % RIM_SLOTS) / float(RIM_SLOTS)) * DRIFT_REST_SPREAD_M
	return _server_to_world(offset) + spread


func _spawn_work_agent(wire_id: int, sid: String) -> void:
	if _agents.has(sid):
		_embodied[wire_id] = sid
		return
	var template: PackedScene = load(AGENT_TEMPLATE_PATH)
	if template == null:
		push_warning("AgentAvatar template missing")
		return
	var agent: Node3D = template.instantiate()
	agent_spawner.add_child(agent)
	var handle: int = _next_handle
	_next_handle += 1
	var name_s: String = _work_agent_name(wire_id)
	agent.set_meta("agent_id", sid)
	agent.set_meta("handle", handle)
	agent.set_meta("did", "")
	agent.set_meta("display_name", name_s)
	agent.set_meta("layer", WORK_LAYER)
	agent.set_meta("wire_id", wire_id)
	if agent.has_method("set_work_identity"):
		agent.set_work_identity(name_s)
	if agent.has_method("set_role"):
		agent.set_role(AgentRole.infer(name_s, ""))
	agent.set_meta("rim_index", _rim_slot_cursor)
	# ADR-2135: a new agent materialises at the triangle's centroid
	var rim: Vector3 = _drift_rest_slot(wire_id, _rim_slot_cursor)
	_rim_slot_cursor += 1
	agent.global_position = rim
	if agent.has_method("set_alpha"):
		agent.set_alpha(0.0)
	_agents[sid] = agent
	_agent_by_handle[handle] = sid
	_embodied[wire_id] = sid
	if _selection != null and _selection.has_method("register_identity"):
		_selection.register_identity(handle, "wire:%d" % wire_id)
	_choreo.add_agent(sid, rim, 0.0, rim)


func _despawn_work_agent(wire_id: int) -> void:
	var sid: String = _embodied.get(wire_id, "")
	_embodied.erase(wire_id)
	_choreo.remove_agent(sid)
	if _effects != null:
		_effects.clear_ring(sid)
	if not _agents.has(sid):
		return
	var agent: Node3D = _agents[sid]
	var handle: int = agent.get_meta("handle", 0)
	_agent_by_handle.erase(handle)
	_agents.erase(sid)
	clear_agent_case(sid)
	agent.queue_free()


func _refresh_reduced_motion() -> void:
	var comfort := get_tree().get_first_node_in_group("xr_visual_environment")
	if comfort != null and comfort.has_method("get_visual_comfort"):
		var state: Dictionary = comfort.call("get_visual_comfort")
		_reduced_motion = bool(state.get("reduced_motion", true))
	_choreo.reduced_motion = _reduced_motion
	if _portals != null:
		_portals.reduced_motion = _reduced_motion
	if _splat != null:
		_splat.reduced_motion = _reduced_motion
	if _memory_cloud != null:
		_memory_cloud.reduced_motion = _reduced_motion
	if _effects != null:
		_effects.reduced_motion = _reduced_motion
	if _beat != null:
		_beat.reduced_motion = _reduced_motion


func _ensure_effects() -> void:
	if _effects != null or agent_effects_root == null:
		return
	_effects = AgentEffects.new()
	_effects.name = "AgentEffects"
	agent_effects_root.add_child(_effects)


func _update_agents(delta: float) -> void:
	if _agents.is_empty():
		return
	# Conversation-layer avatars (did:nostr) sit on the proxemics arc.
	_resolve_agent_arc()
	var camera: XRCamera3D = _find_xr_camera()
	if camera == null:
		return
	var cam_pos: Vector3 = camera.global_position
	var cam_fwd: Vector3 = -camera.global_transform.basis.z
	var dt_us: int = int(delta * 1_000_000.0)
	# Reuse _update_lod's once-per-frame recompute decision (never re-tick here).
	var recompute_lod: bool = _lod_recompute and _lod_policy != null \
		and _lod_policy.has_method("agent_feature_mask")

	# Work-layer poses: one tick of the single pose owner.
	_ensure_effects()
	_choreo.set_head(cam_pos)
	_choreo.set_graph_centre(_graph_centre_world())
	_choreo.set_scene_edge(SpatialVolume.edge_radius(_overlay_box(), _overlay_world_scale()))
	_choreo.tick(delta)
	if _effects != null:
		_effects.set_head(cam_pos)
	_anchor_ids.clear()
	_anchor_pos.clear()
	var to_server: Transform3D = graph_root.global_transform.affine_inverse() if graph_root != null else Transform3D.IDENTITY

	for agent_id: String in _agents:
		var agent: Node3D = _agents[agent_id]
		if String(agent.get_meta("layer", CONVERSATION_LAYER)) == WORK_LAYER:
			var p: Dictionary = _choreo.pose(agent_id)
			if not p.is_empty():
				agent.global_position = p["pos"]
				if agent.has_method("set_alpha"):
					agent.set_alpha(float(p["alpha"]))
				if agent.has_method("set_aim"):
					agent.set_aim(p["aim"])
				var phase: int = p["phase"]
				if agent.has_method("set_display_state"):
					var engaged: bool = bool(p["working"]) or (phase == AgentChoreography.PH_TRAVEL and bool(p["has_target"]))
					var state: int = 1 if engaged else (4 if bool(p["done"]) else 0)
					if bool(p["no_word"]):
						state = 5
					elif bool(p["blocked"]):
						state = 2            # it waits for its user
					agent.set_display_state(state)
				# Caption only while a task is being announced (travel/arrive),
				# while this agent is the one you selected, or to say it is silent or blocked.
				if agent.has_method("set_caption_visible"):
					var announcing: bool = phase == AgentChoreography.PH_TRAVEL or phase == AgentChoreography.PH_ARRIVE
					agent.set_caption_visible(announcing or bool(p["no_word"]) or bool(p["blocked"]) or agent_id == _selected_agent_id)
				if _effects != null:
					if bool(p["working"]) and bool(p["has_target"]):
						_effects.set_ring(agent_id, p["target_world"])
					else:
						_effects.clear_ring(agent_id)
				_anchor_ids.append(int(agent.get_meta("wire_id", 0)))
				_anchor_pos.append(to_server * (p["pos"] as Vector3))
		var to_agent: Vector3 = agent.global_position - cam_pos
		var dist: float = to_agent.length()
		# Mutual-gaze test: is the user's head-gaze pointed at this agent?
		var gazing: bool = dist > 0.001 and cam_fwd.dot(to_agent / dist) > MUTUAL_GAZE_DOT
		agent.set_viewer_distance(dist)
		if agent.has_method("tick_attention"):
			agent.tick_attention(gazing, cam_pos - agent.global_position, false, 0, Vector3.ZERO, dt_us)
		# LOD feature mask (badge drops first, then cone, core billboards).
		if recompute_lod and agent.has_method("set_feature_mask"):
			var level: int = _lod_policy.classify_distance(dist)
			agent.set_feature_mask(_lod_policy.agent_feature_mask(level))

	_give_badges_room(camera.global_transform, delta)

	for ev: Dictionary in _choreo.take_events():
		var kind: String = String(ev["type"])
		if kind == "complete" and _effects != null:
			_effects.burst(ev["pos"])
		elif kind == "handoff" and _effects != null:
			# Work travels the real edge from the node being left to the next one.
			var sid: String = ev["id"]
			var color: Color = AgentEffects.COLOR_PACKET
			if _agents.has(sid) and (_agents[sid] as Node).has_method("role"):
				color = AgentRole.color_of((_agents[sid] as Node).role())
			_effects.send_packets(ev["from"], ev["to"], color)
		elif kind == "arrive":
			var sid2: String = ev["id"]
			if _agents.has(sid2) and (_agents[sid2] as Node).has_method("flash"):
				(_agents[sid2] as Node).flash()
	# Beam origins follow the bodies (visual-only; physics untouched).
	if _anchor_ids.size() > 0 and _binary_client != null and _binary_client.has_method("set_agent_anchors"):
		_binary_client.set_agent_anchors(_anchor_ids, _anchor_pos)


## How often places are found for the badges; they move there every frame.
const BADGE_ROOM_SEC := 1.0 / 8.0
## An agent within the first angle of the line of sight for LOOK_SEC is the one looked at, until
## the line leaves it by the second.
const LOOK_AT_RAD := 0.07
const LOOK_AWAY_RAD := 0.12
const LOOK_SEC := 0.25
var _badge_room: BadgeRoom = BadgeRoom.new()
var _badge_clock: float = INF
var _looked_at: String = ""
var _look_next: String = ""
var _look_held: float = 0.0


# Lets each agent's badge show what there is room for (ADR-2268).
func _give_badges_room(eye: Transform3D, delta: float) -> void:
	_follow_look(eye, delta)
	_badge_clock += delta
	if _badge_clock >= BADGE_ROOM_SEC:
		_find_badge_places(eye.origin, minf(_badge_clock, 1.0))
		_badge_clock = 0.0
		_badges_placed = true
	_badge_room.glide(delta)
	for agent_id: String in _agents:
		var place: BadgeRoom.Place = _badge_room.place_of(agent_id)
		if place != null:
			_agents[agent_id].place_badge(place.mode(), place.lift, place.more, place.front)


func _find_badge_places(eye: Vector3, waited: float) -> void:
	# One that waits for its user comes before any that is merely near.
	var first := {_selected_agent_id: 1}
	for agent_id: String in _agents:
		if _agents[agent_id].activity() == 2:
			first[agent_id] = 2
	first[_looked_at] = 3
	for controller: XRController3D in [left_controller, right_controller]:
		if controller != null and controller.get_is_active():
			first[_agent_on_ray(controller.global_position, -controller.global_transform.basis.z, AGENT_SELECT_RADIUS)] = 4
	var asks: Array[BadgeRoom.Ask] = []
	for agent_id: String in _agents:
		var ask: BadgeRoom.Ask = _agents[agent_id].badge_ask()
		if ask != null:
			ask.id = agent_id
			ask.first = first.get(agent_id, 0)
			asks.append(ask)
	var taken: Array[Vector4] = []
	var fixed: Array[Label3D] = _name_labels()
	for anchor: Node3D in _pinned_anchors:
		for label: Label3D in anchor.get_children():
			if label.is_visible_in_tree():
				fixed.append(label)
	for label: Label3D in fixed:
		var wide: float = _text_batch.width_of(label)
		var letter: float = label.font_size * label.pixel_size
		var drawn: float = TextBatch.near_scale(letter, wide, eye.distance_to(label.global_position))
		taken.append(BadgeRoom.box_of(eye, label.global_position, wide * drawn,
				letter * BadgeRoom.LINE * (label.text.count("\n") + 1) * drawn))
	_badge_room.settle(asks, eye, taken, waited)


func _follow_look(eye: Transform3D, delta: float) -> void:
	var ahead: Vector3 = -eye.basis.z
	if not _agents.has(_looked_at) or ahead.angle_to(_agents[_looked_at].global_position - eye.origin) > LOOK_AWAY_RAD:
		_looked_at = ""
	var nearest: String = ""
	var least: float = LOOK_AT_RAD
	for agent_id: String in _agents:
		var off: float = ahead.angle_to(_agents[agent_id].global_position - eye.origin)
		if off < least:
			least = off
			nearest = agent_id
	_look_held = _look_held + delta if nearest == _look_next else 0.0
	_look_next = nearest
	if nearest != "" and _look_held >= LOOK_SEC:
		_looked_at = nearest


# Feed the three-resolver arbiter this frame's controller rays, smoothed gaze,
# and agent candidates; drive the dwell reticle from the charge ratio.
func _update_selection(delta: float) -> void:
	if _selection == null or _agents.is_empty():
		return
	var camera: XRCamera3D = _find_xr_camera()
	if camera == null:
		return

	_selection.begin_frame()
	var any_controller: bool = false
	var pulled: bool = false
	var hand: int = 0
	for controller: XRController3D in [left_controller, right_controller]:
		if controller != null and controller.get_is_active():
			any_controller = true
			var trig: float = _controller_trigger(controller)
			pulled = pulled or trig > 0.0 or _press[hand].down
			_selection.push_controller(
				hand,
				controller.global_position,
				-controller.global_transform.basis.z,
				trig,
				true,
				_press[hand].down
			)
			# Keep pushing the hand so the arbiter's edges advance, but a press that
			# something else owns never selects an agent, even after the ray moves on.
			if _press_is_spent(hand, trig) and _selection.has_method("consume_press"):
				_selection.consume_press(hand)
		hand += 1

	# Smoothed head-gaze ray (eye-gaze only if the probe found hardware support).
	var cam_pos: Vector3 = camera.global_position
	var cam_fwd: Vector3 = -camera.global_transform.basis.z
	if _gaze_tracker != null and _gaze_tracker.has_method("resolve"):
		var gdir: Vector3 = _gaze_tracker.resolve(cam_pos, cam_fwd, delta, _eye_gaze_supported)
		_selection.set_gaze(cam_pos, gdir)
	else:
		_selection.set_gaze(cam_pos, cam_fwd)

	# Candidates = the agents (handles), with the core radius + margin.
	var ids := PackedInt32Array()
	var positions := PackedVector3Array()
	var radii := PackedFloat32Array()
	# The arbiter looks at them for a press, or for a stare, which only counts with no
	# controller tracked; otherwise the lists are not built.
	if pulled or not any_controller:
		for agent_id: String in _agents:
			var agent: Node3D = _agents[agent_id]
			ids.append(agent.get_meta("handle", 0))
			positions.append(agent.global_position)
			radii.append(AGENT_SELECT_RADIUS * agent.body_scale())
	_selection.set_candidates(ids, positions, radii)

	# Bare hands out of the cameras' sight are still in use: a stare then selects nothing.
	var hands_free: bool = not any_controller and not (_hands != null and _hands.any_hand())
	_selection.tick(hands_free, Time.get_ticks_usec(), int(delta * 1_000_000.0))

	if hud != null and hud.has_method("set_dwell_charge") and _selection.has_method("charge_ratio"):
		hud.set_dwell_charge(_selection.charge_ratio())


# True when `hand`'s press is no agent selection: it belongs to a panel, a link or a node.
func _press_is_spent(hand: int, trig: float) -> bool:
	return _trigger_claim[hand] in ["hud", "radial", "link", "node", "used"] \
			or _press[hand].stale(trig, GRAB_RELEASE)


func _on_selection_made(handle: int, did_nostr: String, _resolver: int) -> void:
	if not _agent_by_handle.has(handle):
		return
	var agent_id: String = _agent_by_handle[handle]
	_selected_agent_id = agent_id
	# M4-RAY: the arbiter resolved a non-origin agent-node selection — fire the
	# liveness canary once (RES-a / ADR-130 D3).
	_fire_m4_ray_canary(agent_id, did_nostr)
	# If the selected agent is awaiting approval, open the intervention panel.
	if _agent_cases.has(agent_id):
		var c: Dictionary = _agent_cases[agent_id]
		_show_case(c.get("case_id", ""), c.get("summary", ""))


# One-shot POST /api/canary/observe/CANARY-VC-M4-RAY, latched so it fires exactly
# once per session — on the first resolved agent selection. The route is
# unauthenticated (a thin JSON adapter over the LivenessHarness), so no NIP-98
# header is needed. Fail-open: a failed dispatch un-latches so a later selection
# can retry, and never blocks the scene.
func _fire_m4_ray_canary(agent_id: String, did_nostr: String) -> void:
	if _m4_ray_observed or _observe_http == null:
		return
	if not _gate_for_volume(_focused_volume, BackendCaps.CANARY, "liveness canary", true):
		return
	_m4_ray_observed = true
	var url: String = "%s/api/canary/observe/%s" % [_http_base(), CANARY_M4_RAY]
	var body: Dictionary = {
		"evidence": "xr-client selection arbiter resolved agent %s (%s)" % [agent_id, did_nostr],
	}
	var headers := PackedStringArray(["Content-Type: application/json"])
	var err: int = _observe_http.request(url, headers, HTTPClient.METHOD_POST, JSON.stringify(body))
	if err != OK:
		push_warning("GraphScene: M4-RAY observe POST failed to start (%d)" % err)
		_m4_ray_observed = false


# Inbound non-topology JSON on the multiplexed /wss graph socket (M2). The Rust
# BinaryProtocolClient forwards these verbatim via text_message; we parse the
# envelope and route broker:new_case to the HUD intervention panel's entry point.
func _on_graph_text(json: String) -> void:
	var parsed: Variant = JSON.parse_string(json)
	if typeof(parsed) != TYPE_DICTIONARY:
		return
	var msg: Dictionary = parsed
	# settingsUpdated / filter_update_success / graphUpdated (WP2, ADR-2047).
	if _parity != null and _parity.route_text(json, str(msg.get("type", ""))):
		return
	var msg_type: String = str(msg.get("type", ""))
	# beatClock / pong / memory_flash: the beat clock and memory bursts (ADR-2134).
	if _beat != null and _beat.on_text(json, msg_type):
		return
	match msg_type:
		"broker:new_case":
			# A malformed frame can carry a non-Dictionary payload (string, null,
			# array); passing that to a Dictionary-typed param crashes
			# _physics_process. Guard the type before routing.
			var p: Variant = msg.get("payload", {})
			if typeof(p) == TYPE_DICTIONARY:
				_handle_broker_new_case(p)
		"layoutWriteRefused":
			# The operator's role does not allow the drag or pin (ADR-2010), or the page is not in
			# the graph (ADR-2169): say why.
			var refused: Variant = msg.get("data", {})
			if typeof(refused) == TYPE_DICTIONARY and refused.get("nodeId") != null:
				if str(refused.get("action", "")).begins_with("nodeDrag"):
					_let_go_of_refused(int(refused["nodeId"]))
				else:
					_node_menu.refused(int(refused["nodeId"]), refused)
			if typeof(refused) == TYPE_DICTIONARY and hud != null and hud.has_method("flash_notice"):
				hud.flash_notice(str(refused.get("message", "Your role does not allow this.")))
		"memoryRoute":
			# Desktop query route relayed per session (WP7); the layer gates it.
			if _memory_cloud != null:
				_memory_cloud.apply_route_json(json)
		"nodePinAck", "nodeUnpinAck":
			var d: Variant = msg.get("data", {})
			if typeof(d) == TYPE_DICTIONARY and d.has("nodeId"):
				_node_menu.answered(int(d["nodeId"]), msg_type == "nodePinAck")
		"broker:case_decided":
			var done: Variant = msg.get("payload", {})
			if typeof(done) == TYPE_DICTIONARY and hud != null and hud.has_method("forget_case"):
				hud.forget_case(str(done.get("caseId", "")))


func _handle_broker_new_case(payload: Dictionary) -> void:
	var case_id: String = str(payload.get("caseId", ""))
	if case_id.is_empty():
		return
	var summary: String = str(payload.get("title", ""))
	# Surface the case through the HUD's existing intervention entry point.
	_show_case(case_id, summary)


func _tick_reconnect(delta: float) -> void:
	_node_menu.step()
	# Each socket owns its own countdown; firing one reconnects only that socket
	# so a pending graph reconnect can't tear down a live presence socket.
	if _presence_reconnect_timer >= 0.0:
		_presence_reconnect_timer -= delta
		if _presence_reconnect_timer <= 0.0:
			_presence_reconnect_timer = -1.0
			_connect_presence()


func _backoff_delay(attempts: int) -> float:
	return minf(
		RECONNECT_BASE_DELAY_SEC * pow(2.0, float(attempts - 1)),
		RECONNECT_MAX_DELAY_SEC
	)


func _schedule_presence_reconnect() -> void:
	_presence_reconnect_attempts += 1
	_presence_reconnect_timer = _backoff_delay(_presence_reconnect_attempts)
	if _presence_refusal == PRESENCE_NOT_ADMITTED or _room_refused:
		_presence_reconnect_timer = RECONNECT_MAX_DELAY_SEC  # only its owner can change that
	push_warning("GraphScene: presence reconnect attempt %d in %.1fs" % [
		_presence_reconnect_attempts, _presence_reconnect_timer])


func _find_xr_camera() -> XRCamera3D:
	# During an active OpenXR session the XRCamera3D is the viewport's current
	# camera — that is the canonical lookup.
	var viewport_cam: Camera3D = get_viewport().get_camera_3d()
	if viewport_cam is XRCamera3D:
		return viewport_cam as XRCamera3D
	# Before the session is current, and while this scene is still being set up: its own.
	var origin: Node = get_node_or_null("XROrigin3D")
	if origin != null:
		for child: Node in origin.get_children():
			if child is XRCamera3D:
				return child as XRCamera3D
	return null


# Graph (/wss) socket state. `connected` is emitted only once the topology request is on
# the wire (transport.rs), so a live signal always means a usable stream; positions then
# arrive in chunks the client acknowledges (ADR-2141). Clear any pending graph reconnect timer on connect, else a queued
# _tick_reconnect would tear the fresh socket back down.
func _on_conn_connected_changed(conn_id: StringName, connected: bool) -> void:
	if conn_id == &"visionclaw":
		emit_signal("connection_status_changed", connected)
		if not connected:
			_release_grab()
			_clear_graph_mirror()
			_forget_agents()
			if _voice != null:
				_voice.server_changed()
	for vid: StringName in _sources:
		if VOLUME_BINDINGS[vid]["conn"] == conn_id:
			_sources[vid].invalidate()
			if not connected:
				_sources[vid].clear_instances()
	if not connected:
		_clear_selection_for_conn(conn_id)
	# §7.6: a dropped connection's links go with it.
	if not connected and _link_layer != null:
		_link_layer.drop_connection(conn_id)
		_link_sig = []
	_update_offline_labels()
	_sync_hud_backend()
	# The splat listing is fetched from the VisionClaw server: retry a failed (not refused)
	# request when its connection comes up.
	if connected and conn_id == &"visionclaw" and _splat != null and _splat.phase == SplatVolumeScript.Phase.FAILED \
			and not _splat.failure_refused:
		_splat.request_asset(_splat.asset_id)


func _on_conn_topology_changed(conn_id: StringName, _generation: int) -> void:
	# Wire ids are scoped to a topology generation, including active hand holds.
	# The menu's items carry wire ids, which mean nothing in a new generation.
	if _radial != null and conn_id == &"visionclaw":
		_radial.close()
	# A new topology resets the store's highlight mask: re-send from scratch.
	_hl_writer.forget(conn_id)
	if _hover_hl_conn == conn_id:
		_hover_hl_id = -1
		_hover_hl_conn = &""
	for vid: StringName in _sources:
		if VOLUME_BINDINGS[vid]["conn"] == conn_id:
			_release_grab(vid)
	for vid: StringName in _sources:
		if VOLUME_BINDINGS[vid]["conn"] == conn_id:
			_sources[vid].invalidate()
	if conn_id == &"visionclaw":
		_cloud_placed = false
	# Wire ids are per generation: a selection on this connection is void.
	_clear_selection_for_conn(conn_id)
	# §7.5: the old generation's links are void; the join reruns on the next
	# link tick against the new tables.
	if _link_layer != null:
		_link_layer.drop_connection(conn_id)
	_link_sig = []
	_link_join_accum = LINK_JOIN_SEC


# Presence (/ws/presence) socket state, on its own independent backoff.
func _on_presence_connection_changed(connected: bool) -> void:
	if connected:
		_presence_reconnect_attempts = 0
		_presence_reconnect_timer = -1.0
		_presence_refusal = 0
		_room_refused = false
		if _guide != null:
			_guide.admitted()
	else:
		# Who is in the room is not known while it cannot be heard.
		_clear_avatars()
		_set_question_room("")
		_show_participants([])
		_start.interrupted()
		if not _presence_replaced and not _room_waits:
			_schedule_presence_reconnect()


# Why the room's socket could not be opened. A question about its certificate is put by the
# graph connection, which goes to the same server, and answering it dials both again.
func _on_presence_failed(json: String) -> void:
	var why: Variant = JSON.parse_string(json)
	_room_waits = why is Dictionary and NetTrust.asks_wearer(why)
	_room_refused = why is Dictionary and NetTrust.is_refusal(why)
	if why is Dictionary and _guide != null:
		_guide.room_failed(why)


func _on_topology_updated(_edge_count: int) -> void:
	# A fresh topology is a new layout: release any two-hand manual latch so the
	# adaptive fit re-frames the new graph automatically.
	_manual_transform = false
	_two_hand_active = false
	_manip_session_base_scale = -1.0
	_keep_known_nodes()
	_refresh_topology_additive()


# The render store owns the draw lists. Refresh them without changing the view.
func _refresh_topology_additive() -> void:
	for src in _sources.values():
		src.invalidate()
	_selection_dirty = true
	if hud != null:
		_refresh_controls_status()


func _on_avatar_joined(did: String, display_name: String, avatar_id: String) -> void:
	# The same person again, on a new session: one body, not two.
	_on_avatar_left(avatar_id)
	var template: PackedScene = load(AVATAR_TEMPLATE_PATH)
	if template == null:
		push_warning("Avatar template missing")
		return
	var avatar: Node = template.instantiate()
	avatar_spawner.add_child(avatar)
	avatar.set_meta("avatar_id", avatar_id)
	avatar.set_meta("did", did)
	# The server lets nobody in who has not signed its challenge, so it has checked the key.
	# This headset has not, and the badge says which (ADR-130 Decision 6).
	avatar.set_avatar_identity(display_name, did, AvatarScript.Proof.SERVER)
	_avatars[avatar_id] = avatar

	if _voice_router != null and _voice_router.has_method("attach_track"):
		_voice_router.attach_track(did, avatar.global_position)

	emit_signal("avatar_count_changed", _avatars.size())


func _on_avatar_left(avatar_id: String) -> void:
	_start.no_longer_awaited(avatar_id)
	if not _avatars.has(avatar_id):
		return
	var av: Node = _avatars[avatar_id]
	var did: String = av.get_meta("did", "")
	if _voice_router != null and _voice_router.has_method("detach_track") and did != "":
		_voice_router.detach_track(did)
	_avatars.erase(avatar_id)
	av.queue_free()
	emit_signal("avatar_count_changed", _avatars.size())


# Where this person's head and hands are, in the room frame that PeersRoot stands for
# (docs/XR-client.md). The client sends at a fixed rate and only while in a room.
func _send_own_pose() -> void:
	var cam: Node3D = _find_xr_camera()
	if _presence_client == null or cam == null or not _presence_client.has_method("send_pose"):
		return
	# The first pose tells the others which spot is taken.
	if _start.state == StartSpot.State.WAITING:
		return
	var to_room: Transform3D = peers_root.global_transform.affine_inverse()
	var head: Transform3D = to_room * cam.global_transform
	_tell_when_out_of_sight(head.origin)
	var left: Transform3D = to_room * _presence_pose(0)
	var right: Transform3D = to_room * _presence_pose(1)
	_presence_client.send_pose(
			head.origin, head.basis.get_rotation_quaternion(),
			left.origin, left.basis.get_rotation_quaternion(),
			right.origin, right.basis.get_rotation_quaternion(),
			_hand_tracked(left_controller), _hand_tracked(right_controller))


# Poses this far out are not sent (pose_pacer.rs), so the others still see the last one that was.
func _tell_when_out_of_sight(head: Vector3) -> void:
	var watching: int = 0 if RoomSize.is_shared(head) else _avatars.size()
	if watching > _told_out_of_sight:
		_say_in_view("You are too far out for the others to see you move.\nCome back towards the middle.")
	_told_out_of_sight = watching


# --- people at desks, and what everybody points at (ADR-2260) ---

const RoomMarks := preload("res://scripts/room_marks.gd")
const STATE_SEC: float = 0.2

var _room_marks: Node3D = null
# Node classes switched off on the HUD: their nodes keep a position but are not drawn.
var _hidden_types: Dictionary = {}
# Nodes the fold has put away, likewise.
var _folded: Dictionary = {}
var _state_wait: float = 0.0


func _on_participants_changed(json: String) -> void:
	var people: Variant = JSON.parse_string(json)
	_show_participants(people if people is Array else [], people is Array)


func _marks() -> Node3D:
	if _room_marks == null:
		_room_marks = RoomMarks.new()
		_room_marks.name = "RoomMarks"
		add_child(_room_marks)
	return _room_marks


# `known`: the room has said so. It does on joining, also to somebody who is alone.
func _show_participants(people: Array, known: bool = false) -> void:
	_marks().show_people(people)
	if hud != null and hud.has_method("set_people"):
		hud.set_people(RoomMarks.names_here(people, _own_did()), known)
	if hud != null and hud.get("candidates") != null:
		hud.candidates.set_people(people)


# The room that a verdict on a question is given in, and that a question can be shown to.
func _set_question_room(room_urn: String) -> void:
	if hud != null and hud.get("candidates") != null:
		hud.candidates.set_room(room_urn)


# The room is told which question the wearer chose to show it, or none.
func _tell_open_question() -> void:
	if _presence_client != null and _presence_client.has_method("set_open_question"):
		_presence_client.set_open_question(hud.candidates.client.shown_question())


func _own_did() -> String:
	return "did:nostr:%s" % str(_nostr_auth.pubkey_hex()) if _nostr_auth != null else ""


# Where a mark on node `id` of the knowledge graph goes, or empty while it is not drawn.
func _mark_place(id: int) -> Array:
	var cls: int = _vc_conn.class_of(id) if _vc_conn != null else -1
	if cls < 0 or _hidden_types.get(cls, false) or _folded.has(id):
		return []
	var vid: StringName = _volume_of_node(id)
	var v: Node3D = _volumes.get(vid, null)
	var src = _sources.get(vid, null)
	if v == null or src == null or not v.visible_state:
		return []
	return [v.world_from_content(_vc_conn.node_position(id)), src.drawn_radius_of(id)]


# Tell the room what this user has selected and holds. A volume of another backend has ids of its
# own, which would name some other node here.
func _share_state(delta: float) -> void:
	_state_wait -= delta
	if _state_wait > 0.0 or _presence_client == null or not _presence_client.has_method("set_participant_state"):
		return
	_state_wait = STATE_SEC
	var held := PackedInt32Array()
	for hand: int in 2:
		if _grab_id[hand] != -1 and _grab_sent[hand] and _shares_ids(_grab_vol[hand]):
			held.append(_grab_id[hand])
	var head: Variant = _head_in_graph()
	_presence_client.set_participant_state(
			_sel_node if _sel_conn == &"visionclaw" else -1, held,
			head if head != null else Vector3.ZERO, head != null)


func _shares_ids(vid: StringName) -> bool:
	return VOLUME_BINDINGS.get(vid, {}).get("conn", &"") == &"visionclaw"


# Each user sets the size and place of the volumes for themself, so a place in the room means nothing
# to a desk. Its place in the nearest graph volume does.
func _head_in_graph() -> Variant:
	var cam: Node3D = _find_xr_camera()
	if cam == null:
		return null
	var best: StringName = &""
	var nearest: float = INF
	for vid: StringName in _volumes:
		var d: float = _volumes[vid].global_position.distance_to(cam.global_position)
		if _shares_ids(vid) and _volumes[vid].visible_state and d < nearest:
			best = vid
			nearest = d
	return _content_xf(best).affine_inverse() * cam.global_position if best != &"" else null


func _presence_pose(hand: int) -> Transform3D:
	return _ctrl_at(hand).global_transform if _hands == null else _hands.presence_pose(hand)


func _clear_avatars() -> void:
	for avatar_id: String in _avatars.keys():
		_on_avatar_left(avatar_id)


# --- starting spots (start_spot.gd, docs/XR-client.md) ---

# The rig as this scene last left it. If it is anywhere else, the user has moved it.
var _rig_home: Transform3D = Transform3D.IDENTITY


# Everybody who was in the room before this headset has been listed.
func _on_roster_complete() -> void:
	_set_question_room(_room_urn)
	_start.begin(_avatars.keys())


func _update_start(delta: float) -> void:
	if _start.state != StartSpot.State.WAITING:
		return
	_start.tick(delta)
	if _user_has_moved():
		_start.settle()
		return
	if not _start.is_ready():
		return
	if _choose_start() < 0:
		_start.settle()
		return
	# A jump, so in the dark. Another transition may be under way: then again next tick, but not for
	# ever, since nobody sees this person until it is done.
	if _portals == null or _start.overdue() > 2.0:
		_take_start_spot()
	else:
		_portals.change_in_dark(_take_start_spot)


# Or holds a node or a box, which a jump would carry along.
func _user_has_moved() -> bool:
	return _grab_id[0] != -1 or _grab_id[1] != -1 or _box_grab_ctrl != null or _two_hand_active \
			or _teleport_active or (_portals != null and _portals.entered_id() != &"") \
			or not ($XROrigin3D as Node3D).transform.is_equal_approx(_rig_home)


func _choose_start() -> int:
	var people := PackedVector3Array()
	var to_room: Transform3D = peers_root.global_transform.affine_inverse()
	for av: Node3D in _avatars.values():
		if av.is_placed():
			people.append(to_room * av.head_position())
	var cam: Node3D = $XROrigin3D/XRCamera3D
	return StartSpot.choose(to_room * cam.global_position, people, _start.silent())


# Chosen again here: somebody may have come or gone while the view went dark.
func _take_start_spot() -> void:
	if _start.state != StartSpot.State.WAITING:
		return
	var chosen: int = -1 if _user_has_moved() else _choose_start()
	_start.settle()
	if chosen < 0:
		return
	var origin: Node3D = $XROrigin3D
	var head: Vector3 = ($XROrigin3D/XRCamera3D as Node3D).position
	origin.transform = StartSpot.rig_at(StartSpot.spot(chosen), head, origin.position.y)
	_rig_home = origin.transform


func _on_avatar_pose_updated(
	avatar_id: String,
	head_pos: Vector3,
	head_rot: Quaternion,
	has_left: bool,
	has_right: bool,
	left_pos: Vector3,
	left_rot: Quaternion,
	right_pos: Vector3,
	right_rot: Quaternion
) -> void:
	if not _avatars.has(avatar_id):
		return
	_start.no_longer_awaited(avatar_id)
	var av: Node3D = _avatars[avatar_id]
	if av.has_method("apply_pose"):
		# Forward articulated hand transforms so remote avatars get real hands;
		# has_left/has_right gate whether the pos/rot are meaningful.
		av.apply_pose(
			head_pos, head_rot, has_left, has_right,
			left_pos, left_rot, right_pos, right_rot
		)


func _on_node_targeted(node_id: int, _distance: float) -> void:
	_targeted_now = true
	_last_targeted_vol = _grab_volume_of(node_id)
	_last_targeted_ms = Time.get_ticks_msec()
	emit_signal("node_targeted_in_scene", node_id)
	if node_id != _last_targeted_id:
		_last_targeted_id = node_id
		# A tick only under a squeezed trigger: an idle ray crossing a dense graph would
		# otherwise buzz without pause.
		if not _hovering:
			_pulse(_ctrl_at(_grab_eval_hand) if _grab_eval_hand in [0, 1] else null, 0.15, 0.02)


func _on_node_grabbed(node_id: int, position: Vector3) -> void:
	# node_grabbed fires synchronously inside evaluate_ray, which names no hand:
	# _update_interaction records the evaluating hand and its volumes first.
	var hand: int = _grab_eval_hand
	if hand < 0 or hand > 1 or _grab_id[hand] == node_id or _is_held(node_id):
		return
	if _trigger_claim[hand] == "used":
		return
	var ctrl: XRController3D = _ctrl_at(hand)
	# The tube is wider than the cone trigger_pick used, so it can catch a node behind an
	# agent when the cone found none. The nearer agent keeps the press here as well.
	if _trigger_claim[hand] != "node" and ctrl != null:
		var aim: Vector3 = -ctrl.global_transform.basis.z.normalized()
		if _agent_distance(ctrl.global_position, aim) < (position - ctrl.global_position).dot(aim):
			_set_claim(hand, "agent")
			return
	# Double-click = two grabs of the SAME node within the window → open the node's
	# linked page in the HUD instead of grabbing. The grab this second press would
	# start is suppressed cleanly (we return before the grab begins), and the press is
	# used up, so nothing else reads it either.
	var now: float = float(_dc_clock_ms.call()) / 1000.0
	if node_id == _dc_last_id[hand] and (now - _dc_last_time[hand]) <= DOUBLE_CLICK_SEC:
		_dc_last_id[hand] = -1
		_set_claim(hand, "used")
		_open_node_document(node_id)
		return
	_dc_last_id[hand] = node_id
	_dc_last_time[hand] = now
	var vid: StringName = _grab_volume_of(node_id)
	var ctrl_basis: Variant = ctrl.global_transform.basis if ctrl != null else null
	if _begin_grab(hand, vid, node_id, ctrl.global_position if ctrl != null else Vector3.ZERO, ctrl_basis, true):
		# The Rust tube may catch a node on a press the cone gave to a frame or nothing.
		if _press[hand].down:
			_set_claim(hand, "node", vid)


# Community colouring with every id 0, which is "in none", is one grey: say why.
func _say_when_no_communities() -> void:
	if hud != null and hud.has_method("flash_notice") and _binary_client != null and _binary_client.has_method("has_communities") \
			and int(_binary_client.get_color_mode()) == 1 and not _binary_client.has_communities():
		hud.flash_notice("No communities to colour: none has been found, so every node is grey. Choose Domain under Colours")


# Resolve a node to its narrativegoldmine slug and hand it to the HUD document
# view. Slug = slugify(metadata_id if present else label). Slugify is idempotent,
# so slugifying a real slug is a no-op and a title-shaped metadata_id is fixed.
func _open_node_document(node_id: int) -> void:
	if hud == null or not hud.has_method("show_document") or _binary_client == null:
		return
	var meta_id: String = _binary_client.meta_id_of(node_id) if _binary_client.has_method("meta_id_of") else ""
	var label: String = _binary_client.label_of(node_id) if _binary_client.has_method("label_of") else ""
	var raw: String = meta_id if meta_id != "" else label
	var slug: String = _slugify(raw)
	if slug == "":
		return
	var title: String = label if label != "" else slug
	_document_node = _node_ref(node_id)
	hud.show_document(title, slug)
	_cue_hud("Page opened: %s" % title.left(40))


# Port of client/src/features/graph/utils/pageLinks.ts slugifyLabel: lowercase,
# collapse every run of non [a-z0-9] to a single '-', trim leading/trailing '-'.
func _slugify(s: String) -> String:
	var lower: String = s.to_lower()
	var out: String = ""
	var prev_dash: bool = true  # start true so a leading run doesn't emit a dash
	for i: int in range(lower.length()):
		var ch: String = lower[i]
		if (ch >= "a" and ch <= "z") or (ch >= "0" and ch <= "9"):
			out += ch
			prev_dash = false
		elif not prev_dash:
			out += "-"
			prev_dash = true
	if out.ends_with("-"):
		out = out.substr(0, out.length() - 1)
	return out


# The server ended the presence session, or refused it (close codes in
# docs/reference/websocket-protocol.md). The lost connection is reported next and schedules
# the next try; here the user is told what trying again cannot mend, once.
func _on_presence_kicked(code: int, reason: String) -> void:
	push_warning("GraphScene: presence ended by the server -- %d %s" % [code, reason])
	if code == PRESENCE_REPLACED:
		# This key has joined from elsewhere. Going back in would put that session out, which
		# would come back in turn; so stay out until the user joins again.
		_presence_replaced = true
	if code == _presence_refusal:
		return
	_presence_refusal = code
	if code == PRESENCE_NOT_ADMITTED and _nostr_secret_present and _guide != null:
		_guide.not_admitted(str(_nostr_auth.pubkey_hex()))
		return
	var text: String = ""
	match code:
		PRESENCE_REPLACED:
			text = "You joined this room from another device. Join again to be seen from here."
		PRESENCE_NOT_ADMITTED:
			text = "You cannot see others here: this room admits only people with a role on the server. Ask its owner for one."
			if _nostr_secret_hex.strip_edges().is_empty():
				text = "You cannot see others here: this headset has no key of its own (XR_NOSTR_SECRET)."
				if Refusal.wearer_must_hear():
					text = "You cannot see others here. " + Refusal.key_notice()
		PRESENCE_ROOM_FULL:
			text = "You cannot see others here: the room is full. Join another under Room, or try again later."
	if text != "" and hud != null and hud.has_method("flash_notice"):
		hud.flash_notice(text, PRESENCE_NOTICE_SEC)


# --- Radial node context menu (visual query builder, flagship) --------------
#
# The MENU button (or A/X on Index/Touch-class wands — Vive has no A/X) opens a
# wand-operated radial menu ON the currently targeted node; the menu items combine
# the query-builder mark/clear/execute actions with any extra (future Wave-2
# expand) items. While open, the wand ray drives the menu's SubViewport via its
# pointer_input API (trigger = click), exactly the way the HUD pointer works. The
# same button toggles the menu closed. The press acts at once; held for MENU_HOLD_SEC it
# means "bring me the HUD" instead, and puts the menu away again.
func _update_radial_menu(delta: float = 0.0) -> void:
	if _radial == null:
		return
	# Edge-detect A/X on either controller.
	var ax_down := false
	var ax_ctrl: XRController3D = null
	for controller: XRController3D in [right_controller, left_controller]:
		if controller == null or not controller.get_is_active():
			continue
		# Vive wands have no A/X — their menu button (above the trackpad) opens
		# the node radial; A/X kept for Index/Touch-class controllers.
		if controller.is_button_pressed("menu_button") or controller.is_button_pressed("ax_button"):
			ax_down = true
			ax_ctrl = controller
			break
	if ax_down and not _radial_ax_was_down:
		if _radial.visible:
			_radial.close()
		else:
			_open_radial_on_target(ax_ctrl)
		_menu_held = 0.0
	elif ax_down and _menu_held < MENU_HOLD_SEC:
		_menu_held += delta
		if _menu_held >= MENU_HOLD_SEC:
			if _radial.visible:
				_radial.close()
			summon_hud()
			_pulse(ax_ctrl, 0.4, 0.06)
	_radial_ax_was_down = ax_down

	# Drive the menu with the wand ray while it is open.
	_radial_pointer_controller = null
	for hand: int in 2:
		if _trigger_claim[hand] == "radial":
			_radial_pointer_controller = _ctrl_at(hand)
	if not _radial.visible:
		_radial_trigger_was_down = false
		return
	var panel := _radial.get_node_or_null("MenuPanel") as Node3D
	if panel == null:
		return
	var hit_uv := Vector2(-1.0, -1.0)
	var hit_ctrl: XRController3D = null
	for controller: XRController3D in _pointer_order("radial"):
		if not _hand_tracked(controller):
			continue
		# Arbitration: this controller's ray is nearer the HUD — it owns the HUD, so
		# the radial yields it this frame.
		if controller == _hud_owner:
			continue
		var uv := _ray_hit_menu_uv(controller, panel)
		if uv.x >= 0.0:
			hit_uv = uv
			hit_ctrl = controller
			break
	if hit_ctrl == null:
		# Ray left the panel: release any held click at the last spot so the
		# SubViewport button doesn't latch pressed.
		if _radial_trigger_was_down:
			_radial.pointer_input(_radial_last_px, false)
			_radial_trigger_was_down = false
		return
	_radial_pointer_controller = hit_ctrl
	_radial_last_px = hit_uv
	# A click is a press that began on the menu and has stayed on it since. One that
	# left and came back with the trigger held is spent.
	var hit_hand: int = _hand_of(hit_ctrl)
	var began: bool = _press[hit_hand].edge and _trigger_claim[hit_hand] == ""
	var click: bool = began or (_radial_trigger_was_down and _trigger_claim[hit_hand] == "radial")
	if QB_DEBUG and click != _radial_trigger_was_down:
		print("[QB] radial pointer %s at uv=(%.2f,%.2f)" % ["PRESS" if click else "RELEASE", hit_uv.x, hit_uv.y])
	if began:
		_set_claim(hit_hand, "radial")
	_radial_trigger_was_down = click
	_radial.pointer_input(hit_uv, click)


# Open the radial on the node the given controller's ray is aimed at. No-op when
# the ray isn't on a node.
func _open_radial_on_target(controller: XRController3D) -> void:
	# Pointed at the panel, Menu is not about the node behind it.
	if not _hand_tracked(controller) or _binary_client == null or _ray_on_panel(controller):
		return
	var hit: Dictionary = _pick_volume_node(controller.global_position, -controller.global_transform.basis.z)
	if hit.is_empty():
		# Empty space: open the search-and-teleport "top labels" radial instead
		# (Feature 2 — the wand-friendly, keyboardless search path).
		_open_top_labels_radial(controller)
		return
	var vid: StringName = hit["volume"]
	# The menu's actions are VisionClaw queries on a wire id, and another server's ids
	# name other nodes there.
	if not _gate_for_volume(vid, BackendCaps.PATTERN_QUERY, "the node menu"):
		return
	var node_id: int = int(hit["node_id"])
	_radial_node_id = node_id
	_radial_vol = vid
	open_menu(_node_menu.items(node_id, _relations_cache.get(node_id)), hit["world_pos"], str(_binary_client.label_of(node_id)))
	_pulse(controller, 0.3, 0.04)
	_request_node_relations(node_id)


# How far away a menu stands at most, and how large it is a metre away: 36 degrees of view, at
# any distance.
const MENU_FAR_M: float = 2.0
const MENU_SCALE: float = 1.1


## Opens the menu at `at`, or on the way there when that is far off, facing the wearer and always
## the same size to the eye. `title` is read whole on it.
func open_menu(items: Array, at: Vector3, title: String) -> void:
	var cam: XRCamera3D = _find_xr_camera()
	if cam == null:
		_radial.open(items, at, title)
		return
	var eye: Vector3 = cam.global_position
	var to: Vector3 = at - eye if at.distance_to(eye) > 0.01 else -cam.global_transform.basis.z
	# A little nearer than the node, so that it is not buried in it.
	var far: float = clampf(to.length() - 0.15, 0.45, MENU_FAR_M)
	_radial.scale = Vector3.ONE
	_radial.open(items, eye + to.normalized() * far, title)
	_radial.look_at(eye, Vector3.UP)
	_radial.rotate_object_local(Vector3.UP, PI)
	_radial.scale = Vector3.ONE * far * MENU_SCALE


# Menu on empty space: the best-connected nodes, to go to one without a keyboard.
func _open_top_labels_radial(controller: XRController3D) -> void:
	if _binary_client == null or not _binary_client.has_method("top_labels"):
		return
	var items: Array = _top_names(TOP_LABELS_COUNT).map(func(n: Dictionary) -> Dictionary:
		return {"label": n["label"], "action": "teleport:%d" % n["id"]})
	if items.is_empty():
		return
	_radial_node_id = -1
	open_menu(items, controller.global_position - controller.global_transform.basis.z * 1.5, "Go to one of the best-connected nodes")
	_pulse(controller, 0.3, 0.04)


func _top_names(most: int) -> Array:
	var out: Array = []
	for id: int in _binary_client.top_labels(most):
		var label: String = str(_binary_client.label_of(id))
		out.append({"id": id, "label": label if label != "" else "Node %d" % id})
	return out


# The panel's Find place: "find_top", "find_name:<text>", "find_go:<id>".
func _on_find(action: String) -> void:
	if _binary_client == null:
		return
	if action.begins_with("find_go:"):
		var ref: Dictionary = _found.get(int(action.substr(8)), {})
		if not same_node(ref) or not _binary_client.can_find(ref["id"], _voice.searched_classes()):
			hud.flash_notice("That node is no longer there. Pick another.", 4.0)
			_find_again()
			return
		_say_of_node(_voice.go(ref["id"])[0])
		return
	_find_last = action
	_find_again()


# Shows the last search as the present graph answers it.
func _find_again() -> void:
	_find_due = -1.0
	if _find_last == "" or hud == null:
		return
	_found.clear()
	var status: String = NO_GRAPH
	var ids: Array = []
	if _graph_here and _known_nodes() > 0:
		if _find_last.begins_with("find_name:"):
			var wanted: String = _find_last.substr(10)
			var found: Dictionary = _binary_client.find_named(wanted, _voice.searched_classes())
			ids = Array(found["ids"]).slice(0, FIND_ROWS)
			var total: int = int(found["total"])
			status = "Nothing in the boxes shown is called “%s”. Try a part of the name." % wanted
			if total > ids.size():
				status = "“%s” is in %d names. These are the best; type more of the name for others." % [wanted, total]
			elif total > 0:
				status = "Found for “%s”. Press one to go to it." % wanted
		else:
			ids = _top_names(FIND_ROWS).map(func(n: Dictionary) -> int: return n["id"])
			status = NO_GRAPH if ids.is_empty() else "The best-connected nodes. Press one to go to it."
	for id: int in ids:
		_found[id] = _node_ref(id)
	hud.set_found_names(status, _found.values())


# --- Feature 1: predicate expansion in the node radial ----------------------

# GET {base}/api/graph/node/{id}/relations, for the wheel's Relations.
func _request_node_relations(node_id: int) -> void:
	if _relations_http == null:
		return
	if not _gate_for_volume(_radial_vol, BackendCaps.NODE_RELATIONS, "node relations", true):
		return
	var url := "%s/api/graph/node/%d/relations" % [_http_base(), node_id]
	var headers := _auth_headers(url, "GET", "")
	_relations_http.cancel_request()  # supersede any in-flight fetch for a prior node
	var err := _relations_http.request(url, headers, HTTPClient.METHOD_GET)
	if err != OK:
		push_warning("GraphScene: relations GET failed to start (%d)" % err)


func _on_relations_completed(result: int, code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	var parsed: Variant = JSON.parse_string(body.get_string_from_utf8()) \
			if result == HTTPRequest.RESULT_SUCCESS and code >= 200 and code < 300 else null
	var node_id: int = _radial_node_id
	var known: Variant = "not available"
	if parsed is Dictionary:
		node_id = int(parsed.get("nodeId", parsed.get("node_id", _radial_node_id)))
		known = _build_expansion_items(parsed)
		_relations_cache[node_id] = known
	if _radial != null and _radial_node_id == node_id and node_id >= 0:
		_radial.refresh(_node_menu.items(node_id, _relations_cache.get(node_id, known)))


# Build the radial expansion items from a relations response. Expected shape:
# {"outgoing":[{"edgeType":str,"count":int,"label":str?}], "incoming":[...]}. Falls
# back to the edgeType as the label. Action grammar "expand:<direction>:<edgeType>".
func _build_expansion_items(data: Dictionary) -> Array:
	var items: Array = []
	for dir_key: String in ["outgoing", "incoming"]:
		var arrow: String = "→" if dir_key == "outgoing" else "←"
		var rels: Variant = data.get(dir_key, [])
		if typeof(rels) != TYPE_ARRAY:
			continue
		for rel: Variant in rels:
			if typeof(rel) != TYPE_DICTIONARY:
				continue
			var edge_type: String = str(rel.get("edgeType", rel.get("edge_type", "")))
			if edge_type.is_empty():
				continue
			var count: int = int(rel.get("count", 0))
			var label: String = str(rel.get("label", edge_type))
			items.append({
				"label": "%s  %s  (%d)" % [arrow, label, count],
				"action": "expand:%s:%s" % [dir_key, edge_type],
			})
	return items


# POST {base}/api/graph/node/{id}/expand {edgeType,direction,limit}. The returned
# nodes are already in the position stream; the response's edges are additively
# merged into the topology (no re-fit) on completion.
func _expand_node(node_id: int, direction: String, edge_type: String) -> void:
	if _expand_http == null or node_id < 0:
		return
	if not _gate_for_volume(_radial_vol, BackendCaps.NODE_RELATIONS, "node expansion"):
		return
	var url := "%s/api/graph/node/%d/expand" % [_http_base(), node_id]
	var body := JSON.stringify({"edgeType": edge_type, "direction": direction, "limit": EXPAND_LIMIT})
	_expand_http.cancel_request()
	var err := _expand_http.request(url, _auth_headers(url, "POST", body), HTTPClient.METHOD_POST, body)
	if err != OK:
		push_warning("GraphScene: expand POST failed to start (%d)" % err)


func _on_expand_completed(result: int, code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	if result != HTTPRequest.RESULT_SUCCESS or code < 200 or code >= 300:
		return
	var parsed: Variant = JSON.parse_string(body.get_string_from_utf8())
	if typeof(parsed) != TYPE_DICTIONARY:
		return
	# Collect the returned edges into a flat [s0,t0,…] pair list + parallel types.
	var edges: Variant = parsed.get("edges", [])
	if typeof(edges) != TYPE_ARRAY:
		return
	var pairs := PackedInt32Array()
	var types := PackedStringArray()
	for e: Variant in edges:
		if typeof(e) != TYPE_DICTIONARY:
			continue
		var s: int = int(e.get("source", e.get("source_id", -1)))
		var t: int = int(e.get("target", e.get("target_id", -1)))
		if s < 0 or t < 0:
			continue
		pairs.push_back(s)
		pairs.push_back(t)
		types.push_back(str(e.get("edgeType", e.get("edge_type", ""))))
	if pairs.is_empty() or _binary_client == null or not _binary_client.has_method("merge_expansion"):
		return
	var added: int = _binary_client.merge_expansion(pairs, types)
	if added > 0:
		_refresh_topology_additive()


# --- Feature 2: teleport to a node ------------------------------------------

# Move the XROrigin so `node_id` sits TELEPORT_FRONT_M in front of the user's gaze,
# then pulse-highlight it. A glide, or with Reduce motion on a cut in the dark, as the
# portals do. Reuses the locomotion frame (origin translation only; no
# rotation) so it composes with the existing manual transform.
func _teleport_to_node(node_id: int) -> void:
	var origin: XROrigin3D = _find_xr_origin()
	if _binary_client == null or origin == null:
		return
	if _any_grab_id() != -1:
		_say_in_view("Let go of the node before travelling")
		return
	var from: Transform3D = origin.transform
	if _reduced_motion and _portals != null:
		if not _portals.change_in_dark(_teleport_cut.bind(node_id)):
			return  # a room transition is under way
	else:
		_teleport_from = origin.transform
		_teleport_to = _teleport_target(origin, node_id)
		_teleport_t = 0.0
		_teleport_active = true
	_remember_move("going to a node", from, _node_ref(node_id))
	_start_teleport_pulse(node_id)


func _teleport_cut(node_id: int) -> void:
	var origin: XROrigin3D = _find_xr_origin()
	if origin != null:
		_teleport_active = false
		origin.transform = _teleport_target(origin, node_id)


# The origin transform that puts `node_id` in front of the camera.
func _teleport_target(origin: XROrigin3D, node_id: int) -> Transform3D:
	var cam: XRCamera3D = _find_xr_camera()
	# Where the node is drawn: in its own volume's box, not always the knowledge one.
	var target_world: Vector3 = _content_xf(_volume_of_node(node_id)) * _binary_client.node_position(node_id)
	# Desired camera position: TELEPORT_FRONT_M back along the camera's forward from
	# the node, keeping the camera height. Forward is -Z of the camera basis.
	var fwd: Vector3 = -cam.global_transform.basis.z
	fwd.y = 0.0
	if fwd.length() < 0.001:
		fwd = Vector3.FORWARD
	fwd = fwd.normalized()
	var desired_cam: Vector3 = target_world - fwd * TELEPORT_FRONT_M
	# Move the origin by the delta between where the camera should be and where it is
	# (origin-space translation = world delta; camera offset within origin is fixed).
	var delta: Vector3 = desired_cam - cam.global_position
	return origin.transform.translated(delta)


# Pulse-highlight the target briefly by borrowing the query-var overlay channel
# (recolour + rim-flag). Guarded: skip if the node is already a genuine query
# var so the transient highlight never clobbers a user's mark.
func _start_teleport_pulse(node_id: int) -> void:
	_teleport_pulse_id = node_id
	_teleport_pulse_t = 0.0
	_teleport_pulse_applied = false
	if _binary_client.has_method("is_query_var") and not _binary_client.is_query_var(node_id):
		if _binary_client.has_method("set_query_var"):
			_binary_client.set_query_var(node_id, 0)
			_teleport_pulse_applied = true


# Advance the teleport glide + pulse each frame; call from _process.
func _update_teleport(delta: float) -> void:
	if _teleport_active:
		var origin: XROrigin3D = _find_xr_origin()
		if origin == null:
			_teleport_active = false
		else:
			_teleport_t += delta / maxf(TELEPORT_GLIDE_SEC, 0.0001)
			var a: float = clampf(_teleport_t, 0.0, 1.0)
			# Smoothstep ease for a comfortable (nausea-safe) glide.
			var e: float = a * a * (3.0 - 2.0 * a)
			origin.transform = _teleport_from.interpolate_with(_teleport_to, e)
			if a >= 1.0:
				_teleport_active = false
	if _teleport_pulse_id >= 0:
		_teleport_pulse_t += delta
		if _teleport_pulse_t >= TELEPORT_PULSE_SEC:
			# Retire the transient highlight (only if we applied it, never a real mark).
			if _teleport_pulse_applied and _binary_client != null and _binary_client.has_method("clear_query_var"):
				_binary_client.clear_query_var(_teleport_pulse_id)
			_teleport_pulse_applied = false
			_teleport_pulse_id = -1


func _find_xr_origin() -> XROrigin3D:
	var cam: XRCamera3D = _find_xr_camera()
	var n: Node = cam
	while n != null:
		if n is XROrigin3D:
			return n as XROrigin3D
		n = n.get_parent()
	return null


# Intersect a controller aim ray with the radial MenuPanel quad; returns viewport
# UV (0..1, y-down) or (-1,-1) on a miss. Mirrors _ray_hit_hud_uv for the smaller
# square panel.
func _ray_hit_menu_uv(controller: XRController3D, panel: Node3D) -> Vector2:
	var to_local: Transform3D = panel.global_transform.affine_inverse()
	var o: Vector3 = to_local * controller.global_position
	var d: Vector3 = (to_local.basis * (-controller.global_transform.basis.z)).normalized()
	if absf(d.z) < 0.00001:
		return Vector2(-1.0, -1.0)
	var t: float = -o.z / d.z
	if t < 0.0 or o.z < 0.0:  # from behind, a panel is not drawn
		return Vector2(-1.0, -1.0)
	var hit: Vector3 = o + d * t
	var half: float = RADIAL_QUAD * 0.5
	if absf(hit.x) > half or absf(hit.y) > half:
		return Vector2(-1.0, -1.0)
	var hit_world: Vector3 = panel.global_transform * hit
	if controller.global_position.distance_to(hit_world) > RAY_LENGTH:
		return Vector2(-1.0, -1.0)
	var u: float = (hit.x + half) / RADIAL_QUAD
	var v: float = 1.0 - (hit.y + half) / RADIAL_QUAD
	return Vector2(u, v)


# Route a chosen radial action. Action grammar: "qb_mark:<id>", "qb_unmark:<id>",
# "qb_toggle_edges" (query builder), and those of node_menu.gd. The menu closes itself before
# it emits (radial_menu.gd).
func _on_radial_item_selected(action: String) -> void:
	if QB_DEBUG:
		print("[QB] item_selected action='%s'" % action)
	if action.begins_with("qb_mark:"):
		_mark_query_var(int(action.substr(8)))
	elif action.begins_with("qb_unmark:"):
		_unmark_query_var(int(action.substr(10)))
	elif action == "qb_toggle_edges":
		_query.use_concrete_edges = not _query.use_concrete_edges
		hud.set_query_edges(_query.use_concrete_edges)
		_mark_query_dirty()  # pattern predicates changed → re-count
	elif action.begins_with("open_page:"):
		_open_node_document(int(action.substr(10)))
	elif action.begins_with("relations:"):
		var about: int = int(action.substr(10))
		open_menu(_relations_cache.get(about, []), _radial.global_position, "Bring in what “%s” is joined to" % str(_binary_client.label_of(about)).left(60))
	elif action.begins_with("pin:") or action.begins_with("unpin:"):
		_node_menu.ask(int(action.get_slice(":", 1)), action.begins_with("pin:"))
	elif action == "radial_ego":
		_on_hud_control(action)
	elif action.begins_with("expand:"):
		# "expand:<direction>:<edgeType>" — Feature 1 predicate expansion.
		var rest := action.substr(7)
		var sep := rest.find(":")
		if sep > 0:
			_expand_node(_radial_node_id, rest.substr(0, sep), rest.substr(sep + 1))
	elif action.begins_with("teleport:"):
		_teleport_to_node(int(action.substr(9)))
	elif action.begins_with("voice_choice:"):
		_voice.choose(int(action.substr(13)))


func _mark_query_var(node_id: int) -> void:
	if _binary_client == null:
		return
	var assigned := _query.mark(node_id)
	_query_refs[node_id] = _node_ref(node_id)
	var has_fn: bool = _binary_client.has_method("set_query_var")
	if QB_DEBUG:
		print("[QB] mark node=%d -> %s (var_count=%d) set_query_var_bound=%s" % [
			node_id, assigned, _query.var_count(), str(has_fn)
		])
	if has_fn:
		_binary_client.set_query_var(node_id, _query.palette_index(node_id))
	_retitle()
	_mark_query_dirty()


func _unmark_query_var(node_id: int) -> void:
	_query_refs.erase(node_id)
	if not _query.unmark(node_id):
		return
	if _binary_client != null and _binary_client.has_method("clear_query_var"):
		_binary_client.clear_query_var(node_id)
	_retitle()
	_mark_query_dirty()


func _clear_query() -> void:
	_query.clear()
	_query_refs.clear()
	if _binary_client != null and _binary_client.has_method("clear_query_vars"):
		_binary_client.clear_query_vars()
	if _planes != null:
		_planes.clear()  # discard any result planes
	_retitle()
	# Reset the preview and hide the HUD panel (no active query).
	_query_dirty = false
	_query_count = -1
	_query_pending = false
	_query_truncated = false
	_refresh_query_hud()


# --- Live count preview (Phase C) -------------------------------------------
#
# The active pattern is the set of visible-graph edges connecting marked nodes,
# with marked nodes as query variables. On every pattern change we debounce ~400ms
# then POST it countOnly to /api/graph/query/pattern; the returned bindingCount is
# staged onto the HUD query panel. Edges carry their concrete predicate (from the
# edge-type wire) unless the "Edges: any" toggle is on — see
# query_builder.gd::derive_triples.
# Decide, once per frame, which panel each active controller's ray owns (nearer
# panel wins), so the HUD and radial pointer handlers never both consume the same
# trigger. Each controller is assigned to at most one panel; a full miss leaves it
# unassigned. Right controller is considered first for a stable tie.
func _arbitrate_pointers() -> void:
	_hud_owner = null
	# A press that clicked the menu stays the menu's until release. It fires and closes
	# the menu at once (ADR-2033), so without this the same pull would go on to press
	# the HUD, or grab a node, behind it.
	_radial_owner = null
	for hand: int in 2:
		if _trigger_claim[hand] == "radial":
			_radial_owner = _ctrl_at(hand)
	var hud_panel: Node3D = null
	if hud != null:
		hud_panel = hud.get_node_or_null("HudPanel") as Node3D
	var radial_panel: Node3D = null
	if _radial != null and _radial.visible:
		radial_panel = _radial.get_node_or_null("MenuPanel") as Node3D
	if hud_panel == null and radial_panel == null:
		return
	for controller: XRController3D in _pointer_order(""):
		if not _hand_tracked(controller) or controller == _radial_owner:
			continue
		var hud_d := _panel_ray_distance(controller, hud_panel, HUD_QUAD_W, HUD_QUAD_H)
		var rad_d := _panel_ray_distance(controller, radial_panel, RADIAL_QUAD, RADIAL_QUAD)
		if hud_d == INF and rad_d == INF:
			continue
		# The radial is a MODAL the user explicitly summoned at a node, so any ray
		# that hits it wins outright — even if the HUD happens to sit nearer along
		# that ray. Without this, a node summoned roughly toward the parked HUD lets
		# the HUD claim the controller and STARVES the radial of all wand input
		# (the "clicks never land / first mark never registers" bug). When the ray
		# misses the radial, fall back to nearer-panel between HUD and (closed)
		# radial. Assign _hud_owner explicitly in the else so both panels can't
		# consume one trigger.
		if rad_d != INF:
			if _radial_owner == null:
				_radial_owner = controller
		elif hud_d != INF:
			if _hud_owner == null:
				_hud_owner = controller


# World distance from `controller` to where its aim ray hits the quad `panel`
# (full sizes quad_w/quad_h), or INF on a miss / beyond reach. Shared by the
# pointer arbitration; the per-panel UV helpers keep their own hit maths.
func _panel_ray_distance(controller: XRController3D, panel: Node3D, quad_w: float, quad_h: float) -> float:
	if controller == null or panel == null:
		return INF
	var to_local: Transform3D = panel.global_transform.affine_inverse()
	var o: Vector3 = to_local * controller.global_position
	var d: Vector3 = (to_local.basis * (-controller.global_transform.basis.z)).normalized()
	if absf(d.z) < 0.00001:
		return INF
	var t: float = -o.z / d.z
	if t < 0.0 or o.z < 0.0:  # from behind, a panel is not drawn
		return INF
	var hit: Vector3 = o + d * t
	if absf(hit.x) > quad_w * 0.5 or absf(hit.y) > quad_h * 0.5:
		return INF
	var hit_world: Vector3 = panel.global_transform * hit
	var dist: float = controller.global_position.distance_to(hit_world)
	if dist > RAY_LENGTH:
		return INF
	return dist


func _update_query_count(delta: float) -> void:
	if not _query_dirty:
		return
	_query_debounce += delta
	if _query_debounce < QUERY_DEBOUNCE_SEC:
		return
	_query_dirty = false
	_send_query_count()


# Mark the pattern changed: invalidate the shown count, bump the revision (so any
# in-flight count is now stale), and restart the debounce.
func _mark_query_dirty() -> void:
	_query_dirty = true
	_query_debounce = 0.0
	_query_count = -1
	_query_pending = true
	_query_revision += 1
	_refresh_query_hud()


func _send_query_count() -> void:
	if _query_http == null or _binary_client == null or not _query.is_active():
		return
	var payload: Dictionary = _query.build_pattern_payload(
		_binary_client.get_edges(), _binary_client.get_edge_types(), true, QUERY_PREVIEW_LIMIT
	)
	var triples: Array = payload["triples"]
	if triples.is_empty():
		# Variables marked but none connected by a visible edge yet: 0 matches, no
		# round-trip needed.
		_query_count = 0
		_query_truncated = false
		_query_pending = false
		_refresh_query_hud()
		return
	if not _gate_for_volume(_focused_volume, BackendCaps.PATTERN_QUERY, "pattern queries", true):
		_query_count = 0
		_query_pending = false
		_refresh_query_hud()
		return
	var url := "%s/api/graph/query/pattern" % _http_base()
	var body := JSON.stringify(payload)
	_query_http.cancel_request()  # supersede any in-flight preview
	var err := _query_http.request(url, _auth_headers(url, "POST", body), HTTPClient.METHOD_POST, body)
	if err != OK:
		push_warning("GraphScene: query count POST failed to start (%d)" % err)
		return
	_query_sent_revision = _query_revision
	_query_pending = true
	_refresh_query_hud()


func _on_query_count_completed(result: int, response_code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	# Drop a stale completion: the pattern changed after this request was sent, so a
	# newer count is pending/in-flight and owns the display.
	if _query_sent_revision != _query_revision:
		return
	_query_pending = false
	var ok := result == HTTPRequest.RESULT_SUCCESS and response_code >= 200 and response_code < 300
	if ok:
		var parsed: Variant = JSON.parse_string(body.get_string_from_utf8())
		if typeof(parsed) == TYPE_DICTIONARY:
			_query_count = int(parsed.get("bindingCount", 0))
			_query_truncated = bool(parsed.get("truncated", false))
	else:
		push_warning("GraphScene: query count failed (result=%d code=%d)" % [result, response_code])
	_refresh_query_hud()


# Push the current summary + count to the HUD query panel (or hide it when no
# query is active). Recomputes triples so the edge count in the summary is fresh.
func _refresh_query_hud() -> void:
	if hud == null or not hud.has_method("set_query_preview"):
		return
	if not _query.is_active():
		if hud.has_method("hide_query_preview"):
			hud.hide_query_preview()
		if hud.has_method("set_marked_vars"):
			hud.set_marked_vars([])
		return
	if _binary_client != null:
		_query.derive_triples(_binary_client.get_edges(), _binary_client.get_edge_types())
	hud.set_query_preview(_query.pattern_summary(), _query_count, _query_pending, _query_truncated)
	# Populate the marked-variable chip list (var name without the leading '?', +label).
	if hud.has_method("set_marked_vars"):
		var rows: Array = []
		for mid: int in _query.marked_ids():
			var vname: String = _query.var_name(mid)
			rows.append({
				"var": vname.substr(1) if vname.begins_with("?") else vname,
				"label": _query_refs[mid]["label"] if same_node(_query_refs.get(mid, {})) else "",
			})
		hud.set_marked_vars(rows)


func _execute_query() -> void:
	if _exec_http == null or _binary_client == null or not _query.is_active():
		return
	if _exec_pending:
		return
	var payload: Dictionary = _query.build_pattern_payload(
		_binary_client.get_edges(), _binary_client.get_edge_types(), false, PLANE_LIMIT
	)
	if (payload["triples"] as Array).is_empty():
		return
	if not _gate_for_volume(_focused_volume, BackendCaps.PATTERN_QUERY, "pattern queries"):
		return
	var url := "%s/api/graph/query/pattern" % _http_base()
	var body := JSON.stringify(payload)
	var err := _exec_http.request(url, _auth_headers(url, "POST", body), HTTPClient.METHOD_POST, body)
	if err != OK:
		push_warning("GraphScene: query execute POST failed to start (%d)" % err)
		return
	_exec_pending = true


func _on_execute_completed(result: int, response_code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	_exec_pending = false
	var ok := result == HTTPRequest.RESULT_SUCCESS and response_code >= 200 and response_code < 300
	if not ok:
		push_warning("GraphScene: query execute failed (result=%d code=%d)" % [result, response_code])
		return
	var parsed: Variant = JSON.parse_string(body.get_string_from_utf8())
	if typeof(parsed) != TYPE_DICTIONARY:
		return
	var bindings: Array = (parsed as Dictionary).get("bindings", [])
	if _planes == null:
		return
	# Server-space gap so layers land ~PLANE_GAP_M apart after the fit scale.
	var gap_server: float = PLANE_GAP_M / maxf(_graph_scale, 0.0001)
	var node_comp: float = _node_radius(OVERLAY_VOLUME) / (NODE_MESH_RADIUS * maxf(_graph_scale, 0.0001))
	var edge_comp: float = EDGE_WORLD_RADIUS / (EDGE_MESH_RADIUS * maxf(_graph_scale, 0.0001))
	# size_lo/size_hi match the main node buffer build (graph_scene.gd:_update_multimesh).
	var spawned: int = _planes.build(
		bindings, _query.triples, gap_server, node_comp,
		0.7, 1.9, edge_comp,
		Callable(self, "_plane_binding_label")
	)
	print("GraphScene: query executed → %d planes" % spawned)


# Header label for a result plane: the first variable's node label.
func _plane_binding_label(binding: Dictionary) -> String:
	for k in binding.keys():
		var id := int(binding[k])
		var lbl: String = _binary_client.label_of(id) if _binary_client != null else ""
		return lbl if lbl != "" else str(id)
	return ""


# ── Shared agents demo (ADR-2142) ─────────────────────────────────────────────
# The demo is produced ONCE, on the server: a director sends ordinary 0x23 frames to every
# client, which this client ingests like any agent action (embodied, beamed and listed exactly as
# live agents are; the scene has no demo branch). The HUD button only asks the server to start or
# stop it. graph_parity.gd decides which, polls the server's state and retires the six reserved
# agents when it stops; this is the HTTP half.

func _post_demo(running: bool) -> bool:
	if _demo_http == null or _demo_pending:
		return false
	if not _gate_for_volume(_focused_volume, BackendCaps.DEMO, "agent demo"):
		return false
	var url := "%s/api/agents/demo" % _http_base()
	var body := JSON.stringify({"running": running})
	var err := _demo_http.request(url, _auth_headers(url, "POST", body), HTTPClient.METHOD_POST, body)
	if err != OK:
		push_warning("GraphScene: demo POST failed to start (%d)" % err)
		return false
	_demo_pending = true
	return true


func _on_demo_completed(result: int, response_code: int, _headers: PackedStringArray, body: PackedByteArray) -> void:
	_demo_pending = false
	if result == HTTPRequest.RESULT_SUCCESS and response_code >= 200 and response_code < 300:
		if _parity != null and _parity.has_method("apply_demo_body"):
			_parity.apply_demo_body(body.get_string_from_utf8())
	else:
		# The server refused (for example an empty graph) or was unreachable: say so.
		var why: String = "Agent demo not changed: the server answered HTTP %d. Try again in a moment." % response_code
		var parsed: Variant = JSON.parse_string(body.get_string_from_utf8())
		if typeof(parsed) == TYPE_DICTIONARY and (parsed as Dictionary).has("error"):
			why = "Agent demo not changed: %s. Try again once that is put right." % String((parsed as Dictionary)["error"]).trim_suffix(".")
		if hud != null and hud.has_method("flash_notice"):
			hud.flash_notice(why, 4.0)
	_reconcile_embodiment()
