extends "res://addons/gut/test.gd"

# M1 identity-badge tests on the human-peer avatar (PRD-023 WP-9). The DID the
# presence join carries must render, and the badge must say who checked it: a
# self-reported nameplate is no identity, and the server's word is not this
# headset's own check.

const AvatarScript := preload("res://scripts/avatar.gd")

const COLOR_VERIFIED := Color(0.75, 1.0, 0.82)
const COLOR_UNVERIFIED := Color(1.0, 0.72, 0.28)


func _make_avatar() -> Node3D:
	var packed: PackedScene = load("res://scenes/Avatar.tscn")
	var avatar: Node3D = packed.instantiate()
	add_child(avatar)
	await get_tree().process_frame
	return avatar


func test_set_identity_populates_nameplate_and_did_badge():
	var avatar: Node3D = await _make_avatar()
	var did := "did:nostr:" + "c".repeat(56) + "0badf00d"
	avatar.set_avatar_identity("Alice", did, AvatarScript.Proof.THIS_HEADSET)
	var nameplate: Label3D = avatar.get_node("Head/Nameplate")
	var badge: Label3D = avatar.get_node("Head/DidBadge")
	assert_eq(nameplate.text, "Alice", "nameplate carries the display name")
	assert_true(badge.text.contains("…0badf00d"), "DID badge shows the …last8 pubkey")
	assert_true(badge.text.contains("✓"), "verified badge carries a check mark")
	assert_eq(badge.modulate, COLOR_VERIFIED, "verified badge colour")
	avatar.queue_free()
	await get_tree().process_frame


func test_unverified_identity_is_distinct():
	var avatar: Node3D = await _make_avatar()
	avatar.set_avatar_identity("Mallory", "did:nostr:" + "d".repeat(64), AvatarScript.Proof.NOBODY)
	var badge: Label3D = avatar.get_node("Head/DidBadge")
	assert_true(badge.text.contains("?"), "unverified badge carries a query mark")
	assert_eq(badge.modulate, COLOR_UNVERIFIED, "unverified badge is amber")
	avatar.queue_free()
	await get_tree().process_frame


# The scene dials a server that is not there, and the refusal, which comes when the other thread
# gets to it, takes every avatar away. Held still, the scene never hears it.
func _hold(scene: Node3D) -> void:
	scene.set_physics_process(false)


func test_what_the_server_checked_is_said_to_be_the_servers_check():
	var scene: Node3D = load("res://scenes/GraphScene.tscn").instantiate()
	add_child(scene)
	_hold(scene)
	await get_tree().process_frame
	scene._on_avatar_joined("did:nostr:" + "a".repeat(60) + "1234", "Alice", "avatar_001")
	var badge: Label3D = scene._avatars["avatar_001"].get_node("Head/DidBadge")
	assert_string_contains(badge.text, "…aaaa1234")
	assert_string_contains(badge.text, "checked by server")
	assert_false(badge.text.contains("✓"), "no tick for a check this headset did not make")
	assert_false(badge.text.contains("?"), "nor doubt about one the server did")
	assert_ne(badge.modulate, COLOR_VERIFIED)
	assert_ne(badge.modulate, COLOR_UNVERIFIED)
	scene.queue_free()
	await get_tree().process_frame


# The scene once gave these labels a LabelSettings, which a Label3D does not have, so they were
# drawn at its default size: a name across a metre of the room.
func test_the_labels_fit_above_a_head():
	var avatar: Node3D = await _make_avatar()
	avatar.set_avatar_identity("Alexandra", "did:nostr:" + "a".repeat(64), AvatarScript.Proof.SERVER)
	await get_tree().process_frame
	for path: String in ["Head/DidBadge", "Head/Nameplate"]:
		var label: Label3D = avatar.get_node(path)
		assert_between(label.get_aabb().size.x, 0.1, 0.6, "%s is no wider than a person" % path)
	avatar.queue_free()
	await get_tree().process_frame


func test_people_without_a_name_are_told_apart():
	var did := "did:nostr:" + "a".repeat(60) + "1234"
	assert_eq(AvatarScript.shown_name("XR User", did), "XR User 1234")
	assert_eq(AvatarScript.shown_name("  ", did), "XR User 1234")
	assert_eq(AvatarScript.shown_name("Alice", did), "Alice")


func test_proof_flips_badge_state():
	var avatar: Node3D = await _make_avatar()
	avatar.set_avatar_identity("Bob", "did:nostr:" + "e".repeat(64), AvatarScript.Proof.NOBODY)
	var badge: Label3D = avatar.get_node("Head/DidBadge")
	assert_eq(badge.modulate, COLOR_UNVERIFIED, "starts unverified")
	avatar.set_proof(AvatarScript.Proof.THIS_HEADSET)
	assert_eq(badge.modulate, COLOR_VERIFIED, "verified once this headset has checked")
	assert_true(badge.text.contains("✓"), "mark updates on verification")
	avatar.queue_free()
	await get_tree().process_frame


func test_did_badge_drops_at_medium_lod():
	var avatar: Node3D = await _make_avatar()
	avatar.set_avatar_identity("Carol", "did:nostr:" + "f".repeat(64), AvatarScript.Proof.SERVER)
	avatar.set_lod_level(0)
	await get_tree().process_frame
	assert_true(avatar.get_node("Head/DidBadge").visible, "DID badge visible at High")
	avatar.set_lod_level(1)
	await get_tree().process_frame
	assert_false(avatar.get_node("Head/DidBadge").visible, "DID badge drops with the nameplate at Medium")
	avatar.queue_free()
	await get_tree().process_frame


func test_short_did_static_helper():
	var avatar: Node3D = await _make_avatar()
	assert_eq(avatar._short_did(""), "unverified")
	assert_eq(avatar._short_did("did:nostr:aabbccddeeff0011"), "…eeff0011")
	avatar.queue_free()
	await get_tree().process_frame


# Nor may it reorder the line it is on, or draw nothing and pass for no name at all.
func test_a_name_cannot_reorder_or_vanish():
	var did := "did:nostr:" + "a".repeat(60) + "1234"
	assert_eq(AvatarScript.shown_name("Ada%secilA%s" % [char(0x202E), char(0x2066)], did), "AdaecilA")
	for unseen: int in [0x3164, 0x2800, 0x200B, 0xFFA0, 0x115F, 0x200D, 0xE0041]:
		assert_eq(AvatarScript.shown_name(char(unseen).repeat(2), did), "XR User 1234", "U+%04X" % unseen)
	# What joins one emoji to another stays.
	var joined: String = char(0x1F469) + char(0x200D) + char(0x1F4BB)
	assert_eq(AvatarScript.shown_name(joined, did), joined)
