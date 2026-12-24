extends Node3D

const PersonLook := preload("res://scripts/person_look.gd")

## Another person in the room. The avatar's own space is the room frame (docs/XR-client.md):
## metres, floor at y = 0. The node itself stays at the frame's origin and its head and hands move,
## so "where this person is" is [method head_position], never `global_position`.
##
## Only the head and hands are tracked. The body hangs from the head and turns the way it faces; it
## has no arms, and does not lean, step or sit.

## Default hand offsets relative to head when full hand tracking data is unavailable.
const DEFAULT_HAND_OFFSET_Y: float = -0.4
const DEFAULT_HAND_OFFSET_X: float = 0.25
const INTERPOLATION_SPEED: float = 12.0

## A head nearer than this to the viewer's begins to fade, and is gone at the second distance: a
## body that fills the view is worse than none. A ring on the floor then marks where they stand.
const FADE_FROM_M: float = 0.9
const FADE_GONE_M: float = 0.5
const NEAR_RING_HEIGHT_M: float = 0.02

## Heights of the labels above the eyes.
const BADGE_LIFT_M: float = 0.20
const NAME_LIFT_M: float = 0.25
const VOICE_LIFT_M: float = 0.32
## The badge is small print. It goes at this distance, where it can no longer be read, and comes back
## a little nearer. A warning that nobody has checked the key does not go.
const BADGE_GONE_M: float = 2.6
const BADGE_BACK_M: float = 2.4
## A longer name is cut: it would lie across the people on either side.
const NAME_MAX_CHARS: int = 24
## Characters that draw nothing, or reorder or hide what is around them: first and last of each run.
const UNSEEN: Array[Vector2i] = [
	Vector2i(0x00ad, 0x00ad), Vector2i(0x034f, 0x034f), Vector2i(0x061c, 0x061c), Vector2i(0x115f, 0x1160),
	Vector2i(0x17b4, 0x17b5), Vector2i(0x180b, 0x180f), Vector2i(0x200b, 0x200b), Vector2i(0x200e, 0x200f),
	Vector2i(0x202a, 0x202e), Vector2i(0x2060, 0x206f), Vector2i(0x3164, 0x3164), Vector2i(0xfeff, 0xfeff),
	Vector2i(0xffa0, 0xffa0), Vector2i(0xfff0, 0xfffb), Vector2i(0x1bca0, 0x1bca3), Vector2i(0x1d173, 0x1d17a),
	Vector2i(0xe0000, 0xe0fff),
]

## The name a headset gives when its user has set none (XR_DISPLAY_NAME).
const DEFAULT_DISPLAY_NAME: String = "XR User"

## Who has seen this person prove that they hold their key.
enum Proof {
	NOBODY,
	## The server, by the signed challenge at the door. It is the server's word.
	SERVER,
	## This headset, by checking a signature itself. Nothing does so yet.
	THIS_HEADSET,
}

const COLOR_VERIFIED: Color = Color(0.75, 1.0, 0.82)
const COLOR_SERVER_CHECKED: Color = Color(0.82, 0.87, 0.94)
const COLOR_UNVERIFIED: Color = Color(1.0, 0.72, 0.28)

@onready var head: MeshInstance3D = $Head
@onready var body: MeshInstance3D = $Body
@onready var left_hand: MeshInstance3D = $LeftHand
@onready var right_hand: MeshInstance3D = $RightHand
@onready var nameplate: Label3D = $Head/Nameplate
@onready var did_badge: Label3D = $Head/DidBadge
@onready var voice_indicator: MeshInstance3D = $Head/VoiceIndicator
@onready var near_ring: MeshInstance3D = $NearRing

## Identity carried from the presence join (graph_scene.gd:431 sets `did` meta).
var _did: String = ""
var _proof: Proof = Proof.NOBODY

## Current LOD level (0=High, 1=Med, 2=Low, 3=Culled).
var _lod_level: int = 0

## Target transforms for interpolation.
var _target_head_pos: Vector3 = Vector3.ZERO
var _target_head_basis: Basis = Basis.IDENTITY
var _target_left_pos: Vector3 = Vector3.ZERO
var _target_left_basis: Basis = Basis.IDENTITY
var _target_right_pos: Vector3 = Vector3.ZERO
var _target_right_basis: Basis = Basis.IDENTITY
var _has_left: bool = false
var _has_right: bool = false
var _has_received_pose: bool = false

## How solid the body is, 0..1 (see FADE_FROM_M).
var _solidity: float = 1.0
## One material for all the parts of this person.
var _material: StandardMaterial3D = null
var _badge_in_reach: bool = true


func _ready() -> void:
	# The scene's material is shared by every avatar; each fades on its own.
	_material = head.material_override.duplicate()
	for part: MeshInstance3D in [head, body, left_hand, right_hand]:
		part.material_override = _material
	near_ring.material_override = near_ring.material_override.duplicate()
	_apply_look()


# The colour and mark that this person's key gives them.
func _apply_look() -> void:
	if _material == null:
		return
	var look: Vector2i = PersonLook.of_key(_did)
	head.mesh = PersonLook.head_mesh(look.x, look.y)
	body.mesh = PersonLook.body_mesh(look.x, look.y)
	left_hand.mesh = PersonLook.hand_mesh(look.x, true)
	right_hand.mesh = PersonLook.hand_mesh(look.x, false)
	(near_ring.material_override as StandardMaterial3D).albedo_color = PersonLook.COLOURS[look.x]


## Whether it is known where this person is.
func is_placed() -> bool:
	return _has_received_pose


## Where this person's head is, in the world.
func head_position() -> Vector3:
	return head.global_position


## Tells the avatar how far its head is from the viewer's.
func set_viewer_distance(metres: float) -> void:
	var solidity: float = smoothstep(FADE_GONE_M, FADE_FROM_M, metres)
	if solidity != _solidity:
		_solidity = solidity
		_material.albedo_color.a = _solidity
		_material.transparency = BaseMaterial3D.TRANSPARENCY_DISABLED if _solidity >= 1.0 \
				else BaseMaterial3D.TRANSPARENCY_ALPHA
		near_ring.visible = _solidity < 1.0
	_badge_in_reach = metres < (BADGE_GONE_M if _badge_in_reach else BADGE_BACK_M)
	_set_label_visibility(_lod_level == 0 and _solidity > 0.0)


func set_display_name(display_name: String) -> void:
	if nameplate != null:
		nameplate.text = display_name


## Shows who this person says they are, and who has checked it (M1, PRD-023 WP-9; ADR-130
## Decision 6). The name is the person's own choice and nobody checks it. The key is what
## identifies them, and `proof` says who saw them prove that they hold it.
func set_avatar_identity(display_name: String, did: String, proof: Proof) -> void:
	_did = did
	_proof = proof
	set_display_name(shown_name(display_name, did))
	_apply_look()
	_refresh_did_badge()


func set_proof(proof: Proof) -> void:
	_proof = proof
	_refresh_did_badge()


## The name to show. People who have not chosen one are told apart by the end of their key.
static func shown_name(display_name: String, did: String) -> String:
	var chosen: String = _one_line(display_name).strip_edges()
	if chosen != "" and chosen != DEFAULT_DISPLAY_NAME:
		return chosen if chosen.length() <= NAME_MAX_CHARS else chosen.left(NAME_MAX_CHARS - 1) + "…"
	return ("%s %s" % [DEFAULT_DISPLAY_NAME, did.right(4)]).strip_edges()


# The name is the other person's text, and nothing on the way here limits what is in it. A line
# break would grow the plate over the badge, where it could hide a warning or write its own; an
# override would turn the writing round; and a name that draws nothing would pass for no name.
# The server's `clean_name` (crates/visionclaw-xr-presence) takes out the same characters.
static func _one_line(text: String) -> String:
	var line: String = ""
	var seen: bool = false
	for i: int in text.length():
		var code: int = text.unicode_at(i)
		if _unseen(code):
			continue
		var breaks: bool = code < 0x20 or (code >= 0x7f and code <= 0x9f) or code == 0x2028 or code == 0x2029
		var character: String = " " if breaks or code == 0x2800 else text[i]
		line += character
		# The joiners and variation selectors spell emoji, and are nothing on their own.
		seen = seen or not (character.strip_edges() == "" or code == 0x200c or code == 0x200d
				or (code >= 0xfe00 and code <= 0xfe0f))
	return line if seen else ""


static func _unseen(code: int) -> bool:
	for span: Vector2i in UNSEEN:
		if code >= span.x and code <= span.y:
			return true
	return false


func _refresh_did_badge() -> void:
	if did_badge == null:
		return
	match _proof:
		Proof.THIS_HEADSET:
			did_badge.text = "✓ %s" % _short_did(_did)
			did_badge.modulate = COLOR_VERIFIED
		Proof.SERVER:
			did_badge.text = "%s · key checked by server" % _short_did(_did)
			did_badge.modulate = COLOR_SERVER_CHECKED
		_:
			did_badge.text = "? %s" % _short_did(_did)
			did_badge.modulate = COLOR_UNVERIFIED


# "…<last8>" of the did:nostr pubkey hex; empty DID reads "unverified".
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


func apply_pose(
	head_pos: Vector3,
	head_rot: Quaternion,
	has_left: bool,
	has_right: bool,
	left_pos: Vector3 = Vector3.ZERO,
	left_rot: Quaternion = Quaternion.IDENTITY,
	right_pos: Vector3 = Vector3.ZERO,
	right_rot: Quaternion = Quaternion.IDENTITY
) -> void:
	var first: bool = not _has_received_pose
	_has_received_pose = true
	_target_head_pos = head_pos
	_target_head_basis = Basis(head_rot)
	_has_left = has_left
	_has_right = has_right

	if has_left:
		if left_pos == Vector3.ZERO and left_rot == Quaternion.IDENTITY:
			_target_left_pos = head_pos + Vector3(-DEFAULT_HAND_OFFSET_X, DEFAULT_HAND_OFFSET_Y, 0.0)
			_target_left_basis = Basis(head_rot)
		else:
			_target_left_pos = left_pos
			_target_left_basis = Basis(left_rot)

	if has_right:
		if right_pos == Vector3.ZERO and right_rot == Quaternion.IDENTITY:
			_target_right_pos = head_pos + Vector3(DEFAULT_HAND_OFFSET_X, DEFAULT_HAND_OFFSET_Y, 0.0)
			_target_right_basis = Basis(head_rot)
		else:
			_target_right_pos = right_pos
			_target_right_basis = Basis(right_rot)

	if first:
		# Appear where they are, rather than fly there from the room's origin.
		_ease(1.0)


func _process(delta: float) -> void:
	if not _has_received_pose:
		return
	_ease(clampf(INTERPOLATION_SPEED * delta, 0.0, 1.0))


# Move the body `weight` of the way to where the last pose put it.
func _ease(weight: float) -> void:
	if head != null:
		head.transform.origin = head.transform.origin.lerp(_target_head_pos, weight)
		head.transform.basis = _slerp_rotation(head.transform.basis, _target_head_basis, weight)
		_hang_from_head()

	if left_hand != null:
		left_hand.visible = _has_left and _lod_level < 2
		if _has_left:
			left_hand.transform.origin = left_hand.transform.origin.lerp(_target_left_pos, weight)
			left_hand.transform.basis = _slerp_rotation(left_hand.transform.basis, _target_left_basis, weight)

	if right_hand != null:
		right_hand.visible = _has_right and _lod_level < 2
		if _has_right:
			right_hand.transform.origin = right_hand.transform.origin.lerp(_target_right_pos, weight)
			right_hand.transform.basis = _slerp_rotation(right_hand.transform.basis, _target_right_basis, weight)


# The body, the labels and the floor ring follow the head as it is drawn.
func _hang_from_head() -> void:
	near_ring.position = Vector3(head.position.x, NEAR_RING_HEIGHT_M, head.position.z)
	# The line through the ears stays level when somebody looks up or down, where the line of sight
	# would point nowhere. With the head on its side it says nothing, and the body stays as it was.
	var turned: Basis = head.transform.basis
	var right := Vector3(turned.x.x, 0.0, turned.x.z)
	if right.length_squared() > 0.04:
		right = right.normalized()
		body.transform.basis = Basis(right, Vector3.UP, right.cross(Vector3.UP))
	body.transform.origin = head.transform * PersonLook.NECK
	# Over the head whichever way it is tilted.
	var upright: Basis = turned.inverse()
	var crown: Vector3 = body.transform.basis.z * PersonLook.NECK.z
	did_badge.position = upright * (crown + Vector3.UP * BADGE_LIFT_M)
	nameplate.position = upright * (crown + Vector3.UP * NAME_LIFT_M)
	voice_indicator.position = upright * (crown + Vector3.UP * VOICE_LIFT_M)


# Rotation ease via quaternions. Basis.slerp casts both operands to Quaternion
# and requires them orthonormal; easing a Basis toward a target every frame lets
# float error accumulate until the cast fails, Godot logs an error per frame and
# the step is lost — at high frame rates (small delta, many frames) the head
# never reached its target (86° short after 3 000 frames, 2026-10-07). Slerping
# the rotation quaternions and rebuilding the basis keeps it orthonormal; any
# node scale is carried over unchanged.
static func _slerp_rotation(from: Basis, to: Basis, weight: float) -> Basis:
	var q: Quaternion = from.get_rotation_quaternion().slerp(to.get_rotation_quaternion(), weight)
	return Basis(q).scaled(from.get_scale())


func set_lod_level(level: int) -> void:
	_lod_level = level
	match level:
		0:  # High -- everything visible
			visible = true
			_set_label_visibility(true)
			if left_hand != null:
				left_hand.visible = _has_left
			if right_hand != null:
				right_hand.visible = _has_right
		1:  # Medium -- hide nameplate + DID badge (labels drop first)
			visible = true
			_set_label_visibility(false)
			if left_hand != null:
				left_hand.visible = _has_left
			if right_hand != null:
				right_hand.visible = _has_right
		2:  # Low -- hide labels and hands
			visible = true
			_set_label_visibility(false)
			if left_hand != null:
				left_hand.visible = false
			if right_hand != null:
				right_hand.visible = false
		3:  # Culled -- hide entirely
			visible = false


func _set_label_visibility(shown: bool) -> void:
	if nameplate != null:
		nameplate.visible = shown
	if did_badge != null:
		did_badge.visible = shown and (_badge_in_reach or _proof == Proof.NOBODY)


func set_speaking(active: bool) -> void:
	if voice_indicator != null:
		voice_indicator.visible = active
