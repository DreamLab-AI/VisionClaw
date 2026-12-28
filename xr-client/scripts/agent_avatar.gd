extends Node3D

## Geometric agent embodiment (PRD-023 WP-9 M3, ADR-130 Decision 4).
##
## The visible half of M3: a crystal-orb core, a translucent gaze cone oriented
## by the Rust attention output, and a screen-facing DID badge. Every threshold
## and state transition lives in Rust (`avatar_state.rs` → AgentAvatarNode); this
## script only wires those outputs to scene nodes and animates colour/motion.
## The nodes are places: crowd_view.gd draws every agent's body, from where they
## are, [method core_colour], [method core_glow], [method alpha] and [method body_scale].
## Body/face tracking are out of scope (neither the current Vive/SteamVR rig
## nor the planned Quest 3 target exposes them to us) and never appear here.

# Activity ordinals mirror AgentActivity::as_u8 (agent_presence.rs:72).
const ACT_IDLE: int = 0
const ACT_WORKING: int = 1
const ACT_AWAITING: int = 2
const ACT_SPEAKING: int = 3
const ACT_DONE: int = 4
# Work layer only, so not in the Rust machine: nothing heard for over a minute (ADR-2266).
const ACT_NO_WORD: int = 5

# LOD feature bits mirror lod.rs AGENT_FEAT_* (agent_feature_mask).
const FEAT_BADGE: int = 1
const FEAT_CONE: int = 2
const FEAT_CORE_MESH: int = 4
const FEAT_CORE_BILLBOARD: int = 8

# Legible-not-realistic state palette (copresence brief §1). Idle reads calm,
# working reads active, awaiting-approval reads a saturated amber that demands
# attention — the state the operator must act on.
const COLOR_IDLE: Color = Color(0.50, 0.58, 0.68)
const COLOR_WORKING: Color = Color(0.3, 0.9, 0.72)
const COLOR_AWAITING: Color = Color(1.0, 0.62, 0.12)
const COLOR_SPEAKING: Color = Color(0.7, 0.85, 1.0)
# Done = cyan-white per the XR status palette (docs/explanation/xr-architecture.md
# §7: idle slate / working green / blocked amber-red / done cyan-white); the
# 0.3 alpha carries "finished", the tint keeps it in the palette.
const COLOR_DONE: Color = Color(0.60, 0.85, 1.0)
const COLOR_NO_WORD: Color = Color(0.62, 0.60, 0.72)
const COLOR_WORK_BADGE: Color = Color(0.9, 0.95, 1.0)

const COLOR_VERIFIED: Color = Color(0.75, 1.0, 0.82)
const COLOR_UNVERIFIED: Color = Color(1.0, 0.72, 0.28)

# Gaze-cone length: narrow end at the core, opening forward along the gaze ray.
const CONE_LENGTH: float = 0.6

@onready var core: Node3D = $Core
@onready var gaze_cone: Node3D = $GazeCone
@onready var role_frame: Node3D = $RoleFrame
@onready var pointer: Node3D = $Pointer
@onready var badge: Label3D = $Badge

const AgentRole := preload("res://scripts/agent_role.gd")
const TextBatch := preload("res://scripts/text_batch.gd")
const CORE_RADIUS: float = 0.14
const POINTER_LENGTH: float = 0.09
const POINTER_GAP: float = 0.004
const FLASH_SEC: float = 0.6
const BadgeRoom := preload("res://scripts/badge_room.gd")
const XRTheme := preload("res://scripts/xr_theme.gd")
## The most of the view a body may fill across, 12 degrees. It is drawn at its full 0.42 m from
## 2 m on, and nearer than that it gets smaller, so that what is behind it stays in sight.
const WIDEST_RAD: float = 0.21
## Clear height between the frame and the middle of the badge.
const BADGE_RISE: float = 0.10

# Rust AgentAvatarNode — owns the activity machine + gaze-attention model.
var _model: RefCounted = null
var _core_colour: Color = COLOR_IDLE
var _core_glow: float = 0.3

var _activity: int = ACT_IDLE
var _feature_mask: int = FEAT_BADGE | FEAT_CONE | FEAT_CORE_MESH
var _time: float = 0.0
var _reduced_motion: bool = true

var _display_name: String = ""
var _did: String = ""
var _verified: bool = false

# Work-layer embodiment (ADR-140 work layer, keyed by wire id, no DID claim):
# the badge shows name + task caption instead of a DID line, the cone acts as a
# pointer aimed at the work target, and the activity state is set directly by
# the choreography rather than by the Rust conversation-state machine.
var _work_layer: bool = false
var _caption: String = ""
var _caption_visible: bool = true
var _aim: Vector3 = Vector3.ZERO
var _pointed: Vector3 = Vector3.ZERO    # the aim the pointer was last turned to
# Role silhouette + accent (agent_role.gd). Conversation-layer avatars keep the
# gaze cone as their attention cue; work-layer avatars use the pointer instead.
var _role: String = "generic"
var _accent: Color = AgentRole.color_of("generic")
var _cone_enabled: bool = true
var _flash_t: float = 0.0
var _alpha: float = 1.0
var _body_scale: float = 1.0
# The badge in two parts, how wide they are, and what badge_room.gd lets it show.
var _badge_name: String = ""
var _badge_second: String = ""
var _name_wide: float = 0.0
var _full_wide: float = 0.0
var _badge_mode: int = BadgeRoom.FULL
var _badge_more: int = 0
var _badge_lift: float = 0.0
var _badge_foot: float = 0.31           # where it stands before it is lifted, as in the scene


func _ready() -> void:
	_model = AgentAvatarNode.create()
	if _model != null and _model.has_signal("activity_changed"):
		_model.connect("activity_changed", Callable(self, "_on_activity_changed"))

	var comfort := get_tree().get_first_node_in_group("xr_visual_environment")
	if comfort != null:
		var state: Dictionary = comfort.call("get_visual_comfort")
		_reduced_motion = bool(state.get("reduced_motion", true))
		comfort.connect("visual_comfort_changed", _on_visual_comfort_changed)
	_apply_state_visual()
	_refresh_badge()


## Populate the DID badge. `verified` reflects whether the did:nostr passed the
## Schnorr-challenge check (ADR-130 Decision 6); an unverified claim renders
## visually distinct (amber + "?" mark) so it is never mistaken for a trusted
## identity.
func set_avatar_identity(display_name: String, did: String, verified: bool) -> void:
	_display_name = display_name
	_did = did
	_verified = verified
	_refresh_badge()


## Apply an agent signal (ordinals mirror signal_from_i32, avatar_state.rs:418).
func apply_signal(signal_ordinal: int) -> void:
	if _model != null:
		_model.apply_signal(signal_ordinal)


## Advance the gaze-attention model one frame with the user-gaze test result.
func tick_attention(
	user_gazing_at_me: bool,
	dir_to_user: Vector3,
	has_deixis: bool,
	deixis_node: int,
	deixis_dir: Vector3,
	dt_us: int
) -> void:
	if _model != null:
		_model.tick_attention(user_gazing_at_me, dir_to_user, has_deixis, deixis_node, deixis_dir, dt_us)


func activity() -> int:
	return _activity


## Whole-body alpha: core, frame, pointer, cone and badge together, so a parked
## agent reads as one faded object rather than a bright badge on a ghost.
func set_alpha(a: float) -> void:
	_alpha = clampf(a, 0.0, 1.0)
	if badge != null:
		badge.modulate.a = _alpha


func alpha() -> float:
	return _alpha


## Tells the agent how far it is from the viewer's eyes.
func set_viewer_distance(metres: float) -> void:
	_body_scale = clampf(WIDEST_RAD * metres / (2.0 * AgentRole.FRAME_HALF_WIDTH), 0.05, 1.0)
	_stand_badge(metres)


## What is left of the body's full size.
func body_scale() -> float:
	return _body_scale


## What this agent's badge wants of the room there is, or null when it shows none.
func badge_ask() -> BadgeRoom.Ask:
	if badge == null or (_feature_mask & FEAT_BADGE) == 0 or not visible or _alpha <= 0.0:
		return null
	var ask := BadgeRoom.Ask.new()
	ask.at = badge.global_position - Vector3.UP * _badge_lift
	ask.letter = badge.font_size * badge.pixel_size
	ask.name_wide = _name_wide
	ask.full_wide = _full_wide
	ask.lines = 1 if _badge_second.is_empty() else 2
	return ask


## Shows as much of the badge as there is room for: `mode` is BadgeRoom's, `lift` how far up, and
## `more` how many other badges had to be left out here. Nodes do not hide one in `front`.
func place_badge(mode: int, lift: float, more: int, front: bool = false) -> void:
	badge.no_depth_test = front
	_badge_lift = lift
	_raise_badge()
	if mode == _badge_mode and more == _badge_more:
		return
	_badge_mode = mode
	_badge_more = more
	_write_badge()


func _stand_badge(metres: float) -> void:
	if badge != null:
		var small: float = TextBatch.near_scale(badge.font_size * badge.pixel_size, 0.0, metres)
		_badge_foot = AgentRole.FRAME_HALF_WIDTH * _body_scale + BADGE_RISE * small
		_raise_badge()


func _raise_badge() -> void:
	var up: float = _badge_foot + _badge_lift
	if badge.position.y != up:
		badge.position.y = up


# The width of a line of the badge, with room for a count of the badges left out.
func _width_of(line: String) -> float:
	if line.is_empty():
		return 0.0
	var font := load(XRTheme.FONT_PATH) as Font
	return font.get_string_size(line, HORIZONTAL_ALIGNMENT_LEFT, -1, badge.font_size).x * badge.pixel_size


func _write_badge() -> void:
	badge.visible = (_feature_mask & FEAT_BADGE) != 0 and _badge_mode != BadgeRoom.OUT
	var text: String = _badge_name if _badge_more == 0 else "%s  +%d" % [_badge_name, _badge_more]
	if _badge_mode == BadgeRoom.FULL and not _badge_second.is_empty():
		text += "\n" + _badge_second
	badge.text = text


## Assign a role (agent_role.gd key): silhouette frame, accent colour, badge
## letters. Unknown keys fall back to the generic hoop.
func set_role(key: String) -> void:
	var k: String = key if AgentRole.is_role(key) else "generic"
	if k == _role:
		return
	_role = k
	_accent = AgentRole.color_of(k)
	_refresh_badge()


func role() -> String:
	return _role


## The colour of its role.
func accent() -> Color:
	return _accent


## Brief emission swell on arrival ("intent flash", 600 ms). Skipped under
## reduced motion — a static arrival ring carries the cue instead.
func flash() -> void:
	if _reduced_motion:
		return
	_flash_t = FLASH_SEC


## Show or hide the task caption line (shown while travelling/arriving and
## while selected, so six permanent captions never crowd the graph).
func set_caption_visible(v: bool) -> void:
	if _caption_visible == v:
		return
	_caption_visible = v
	_refresh_badge()


## Work-layer identity: a wire-id-keyed agent has no DID to claim, so the badge
## shows name + task caption and never a fabricated verification mark.
func set_work_identity(display_name: String) -> void:
	_work_layer = true
	_display_name = display_name
	# Work layer: pointer instead of the social gaze cone.
	_cone_enabled = false
	if gaze_cone != null:
		gaze_cone.visible = false
	_refresh_badge()


func set_task_caption(text: String) -> void:
	if _caption == text:
		return
	_caption = text
	_refresh_badge()


## Point the cone at a world-space direction (the work target). Zero releases
## the override back to the Rust gaze-attention model.
func set_aim(dir: Vector3) -> void:
	_aim = dir


## Set the shown activity directly (work layer: the choreography owns state).
func set_display_state(state: int) -> void:
	if _activity == state:
		return
	_activity = state
	_apply_state_visual()


## Drive per-feature visibility from the Rust LOD feature mask (lod.rs). Badge
## drops first, then the cone, then the frame; the core stays until all is culled.
func set_feature_mask(mask: int) -> void:
	_feature_mask = mask
	if badge != null:
		badge.visible = (mask & FEAT_BADGE) != 0 and _badge_mode != BadgeRoom.OUT
	if gaze_cone != null:
		gaze_cone.visible = (mask & FEAT_CONE) != 0 and _cone_enabled
	var core_on: bool = (mask & FEAT_CORE_MESH) != 0
	if core != null:
		core.visible = core_on or (mask & FEAT_CORE_BILLBOARD) != 0
	# Frame and pointer go at 15 m, where the policy asks for less than the full core.
	if role_frame != null:
		role_frame.visible = core_on
	if pointer != null:
		pointer.visible = core_on and _work_layer and _aim.length_squared() > 0.000001
	visible = mask != 0


func _on_activity_changed(state: int) -> void:
	_activity = state
	_apply_state_visual()


func _process(delta: float) -> void:
	_time += delta
	if _flash_t > 0.0:
		_flash_t = maxf(_flash_t - delta, 0.0)
	_orient_gaze_cone()
	_orient_pointer()
	_animate_motion()


# Pointer: a small cone whose tip points along the aim direction, its base just
# off the core surface. The CylinderMesh axis is +Y (tip at +Y/2).
func _orient_pointer() -> void:
	if pointer == null:
		return
	var show: bool = _work_layer and (_feature_mask & FEAT_CORE_MESH) != 0 and _aim.length_squared() > 0.000001
	pointer.visible = show
	if not show or _aim == _pointed:
		return
	_pointed = _aim
	var d: Vector3 = _aim.normalized()
	var basis := _basis_from_y(d)
	pointer.transform = Transform3D(basis, d * (CORE_RADIUS + POINTER_GAP + POINTER_LENGTH * 0.5))


## Take a role-accent emission boost from the arrival flash (0..1).
func flash_level() -> float:
	return clampf(_flash_t / FLASH_SEC, 0.0, 1.0)


# Orient the gaze cone so its axis (the CylinderMesh +Y) lies along the Rust
# attention direction, narrow end at the core. Built basis-first (not look_at)
# because the mesh axis is +Y, not -Z.
func _orient_gaze_cone() -> void:
	if gaze_cone == null or not gaze_cone.visible:
		return
	var gdir: Vector3 = _aim
	if gdir.length() < 0.001:
		if _model == null:
			return
		gdir = _model.gaze_dir()
	if gdir.length() < 0.001:
		return
	var basis := _basis_from_y(gdir.normalized())
	# Offset the mesh forward by half its length so the narrow end sits at the
	# core and the cone opens along the gaze ray.
	gaze_cone.transform = Transform3D(basis, basis.y * (CONE_LENGTH * 0.5))


static func _basis_from_y(y_dir: Vector3) -> Basis:
	var y := y_dir.normalized()
	var up := Vector3.UP if absf(y.dot(Vector3.UP)) < 0.99 else Vector3.RIGHT
	var x := up.cross(y).normalized()
	var z := x.cross(y).normalized()
	return Basis(x, y, z)


# Colour + motion per activity (copresence brief §1): idle slow bob + dim,
# working steady pulse, awaiting-approval saturated + attention motion.
func _animate_motion() -> void:
	if core == null:
		return
	if _reduced_motion:
		core.position.y = 0.0
		_set_emission(0.55 if _activity == ACT_AWAITING else 0.3)
		return
	match _activity:
		ACT_IDLE:
			core.position.y = sin(_time * 1.2) * 0.02
			_set_emission(0.3)
		ACT_WORKING:
			# Slow breathing (~0.8 Hz, ±10 %) — the beam, ring and caption carry
			# "working"; a 6 Hz flicker only reads as noise in the headset.
			core.position.y = 0.0
			var pulse: float = sin(_time * 5.0)
			_set_emission(0.55 + pulse * 0.06)
		ACT_AWAITING:
			# Saturated colour and a sharper attention bob — this is the state
			# the operator must act on.
			core.position.y = sin(_time * 3.5) * 0.035
			var att: float = 0.5 + 0.5 * sin(_time * 4.0)
			_set_emission(0.75 + att * 0.4)
		ACT_SPEAKING:
			core.position.y = 0.0
			var talk: float = 0.5 + 0.5 * sin(_time * 9.0)
			_set_emission(0.5 + talk * 0.35)
		ACT_DONE:
			core.position.y = sin(_time * 0.5) * 0.008
			_set_emission(0.12)
		ACT_NO_WORD:
			core.position.y = 0.0
			_set_emission(0.2)


func _set_emission(energy: float) -> void:
	_core_glow = energy + flash_level() * 0.9


## The colour of the state it is in.
func core_colour() -> Color:
	return _core_colour


## How much the core shines of its own.
func core_glow() -> float:
	return _core_glow


func _apply_state_visual() -> void:
	var col: Color = COLOR_IDLE
	match _activity:
		ACT_WORKING:
			col = COLOR_WORKING
		ACT_AWAITING:
			col = COLOR_AWAITING
		ACT_SPEAKING:
			col = COLOR_SPEAKING
		ACT_DONE:
			col = COLOR_DONE
		ACT_NO_WORD:
			col = COLOR_NO_WORD
	_core_colour = col


func _refresh_badge() -> void:
	if badge == null:
		return
	var first: String = ""
	var second: String = ""
	if _work_layer:
		badge.set_meta(TextBatch.SECOND_FADES, true)     # the task; who somebody is never fades
		first = "%s  %s" % [AgentRole.badge_of(_role), _display_name]
		second = _caption if _caption_visible else ""
		badge.modulate = Color(COLOR_WORK_BADGE.r, COLOR_WORK_BADGE.g, COLOR_WORK_BADGE.b, badge.modulate.a)
	else:
		# With the name, so that a claim nobody has checked is marked however short the badge.
		first = "%s %s" % ["✓" if _verified else "?", _display_name]
		second = _short_did(_did)
		badge.modulate = COLOR_VERIFIED if _verified else COLOR_UNVERIFIED
	if first != _badge_name or second != _badge_second:
		_badge_name = first
		_badge_second = second
		_name_wide = _width_of(first + "  +9")
		_full_wide = maxf(_name_wide, _width_of(second))
	_write_badge()


# "…<last8>" of the did:nostr pubkey hex. An empty DID reads "unverified" — an
# honest absence, never a fabricated identity.
static func _short_did(did: String) -> String:
	if did.strip_edges().is_empty():
		return "unverified"
	var pk: String = did
	var idx: int = did.rfind(":")
	if idx != -1:
		pk = did.substr(idx + 1)
	if pk.length() <= 8:
		return "…" + pk
	return "…" + pk.substr(pk.length() - 8)


func _on_visual_comfort_changed(reduced_motion: bool, _low_cost: bool) -> void:
	_reduced_motion = reduced_motion
