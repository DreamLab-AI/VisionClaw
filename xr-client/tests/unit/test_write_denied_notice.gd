extends "res://addons/gut/test.gd"
const Refusal := preload("res://scripts/refusal.gd")

# Server-routed HUD writes (View 3D/Flat, Hierarchy, Radial, Layout Mode…) share
# _on_physics_completed. A rejected write must (1) reopen the in-flight gate,
# (2) discard the staged value so the HUD never drifts from the backend, and
# (3) record an operator-readable reason WITH the remedy — the dev-headset 401
# trap used to vanish into push_warning. The scene is instantiated without
# entering the tree (no _ready, no sockets), so `hud` is null and only the
# tracked state is exercised here; the HUD strip itself is covered in
# test_hud_tabs.gd::test_flash_notice_overrides_hint_then_expires.

class Told extends Node3D:
	var said: Array[String] = []
	func flash_notice(text: String, _sec: float = 0.0) -> void:
		said.append(text)


func _scene() -> Node3D:
	return (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()


func test_denied_write_discards_stage_and_records_remedy() -> void:
	var gs: Node3D = _scene()
	gs._physics_pending = true
	gs._physics_staged = {"_z_compression": 0.3}
	gs._on_physics_completed(HTTPRequest.RESULT_SUCCESS, 401, PackedStringArray(), PackedByteArray())
	assert_false(gs._physics_pending, "in-flight gate reopens")
	assert_eq(gs._z_compression, 1.0, "staged flat toggle discarded on 401")
	assert_eq(gs._physics_staged.size(), 0, "stage cleared")
	assert_true(gs._last_write_error.contains("HTTP 401"), "reason names the status")
	assert_string_contains(gs._last_write_error, "no key of its own")
	assert_string_contains(gs._last_write_error, "XR_NOSTR_SECRET")
	assert_string_contains(gs._last_write_error, "VISIONCLAW_DEV_MODE=1")
	assert_false(gs._last_write_error.contains("role"), "no role helps somebody unknown")
	gs.free()


func test_forbidden_and_transport_failures_are_described() -> void:
	var gs: Node3D = _scene()
	gs._nostr_secret_present = true
	assert_string_contains(gs._describe_write_failure(HTTPRequest.RESULT_SUCCESS, 403), "role is too low (HTTP 403)")
	var lost: String = gs._describe_write_failure(HTTPRequest.RESULT_CANT_CONNECT, 0)
	assert_string_contains(lost, "could not be reached")
	assert_string_contains(lost, "Check the connection")
	assert_string_contains(gs._describe_write_failure(HTTPRequest.RESULT_SUCCESS, 500), "Try again")
	assert_true(gs._describe_write_failure(HTTPRequest.RESULT_SUCCESS, 500).contains("HTTP 500"), "other codes surface the status")
	gs.free()


func test_successful_write_commits_stage_and_clears_error() -> void:
	var gs: Node3D = _scene()
	gs._last_write_error = "stale"
	gs._physics_pending = true
	gs._physics_staged = {"_z_compression": 0.3}
	gs._on_physics_completed(HTTPRequest.RESULT_SUCCESS, 200, PackedStringArray(), PackedByteArray())
	assert_false(gs._physics_pending, "gate reopens")
	assert_eq(gs._z_compression, 0.3, "staged value committed on 2xx")
	assert_eq(gs._last_write_error, "", "error cleared on success")
	gs.free()


# With a key it is not a key that is missing, and a role helps only against a 403. The texts are the
# server's own (nip98.rs, signed_body.rs, rbac_gate.rs, public_demo.rs).
func test_a_refusal_says_what_is_missing() -> void:
	var why := func(code: int, body: String, key: bool) -> String:
		return Refusal.why(code, body.to_utf8_buffer(), key, Refusal.EDITOR)
	var clock: String = why.call(401, "NIP-98 auth failed: Token expired: created 90s ago (max 60s). Please check your system clock is synchronized.", true)
	assert_string_contains(clock, "date and time on both")
	assert_string_contains(why.call(401, '{"error":"The request body is not the one that was signed"}', true), "on the way")
	var other: String = why.call(401, "NIP-98 auth failed: Invalid signature", true)
	assert_string_contains(other, "did not accept this headset's signature")
	for text: String in [clock, other]:
		assert_false(text.contains("XR_NOSTR_SECRET") or text.contains("Editor"), text)
	var role: String = why.call(403, "Insufficient permissions for this operation", true)
	assert_string_contains(role, "Editor")
	assert_false(role.contains("XR_NOSTR_SECRET") or role.contains("signature"), role)
	assert_string_contains(why.call(403, '{"error":"read_only_demo"}', true), "public demo")


# Layout modes and shells take an Editor, physics and Reset an Admin (rbac_gate.rs).
func test_each_write_names_the_role_it_takes() -> void:
	var gs: Node3D = _scene()
	add_child(gs)
	await get_tree().process_frame
	gs._nostr_secret_present = true
	gs._physics_http.request_completed.disconnect(gs._on_physics_completed)
	for spec: Array in [
			[gs._post_layout_mode.bind("forceDirected"), Refusal.EDITOR], [gs._post_radial.bind({"mode": "dagRank"}), Refusal.EDITOR],
			[gs._put_physics_body.bind({"repelK": 1.0}), Refusal.ADMIN], [gs._post_physics_reset, Refusal.ADMIN]]:
		assert_true(spec[0].call(), "sent")
		gs._physics_http.cancel_request()
		gs._on_physics_completed(HTTPRequest.RESULT_SUCCESS, 403, PackedStringArray(), PackedByteArray())
		assert_string_contains(gs._last_write_error, "This takes %s," % spec[1])
	gs.queue_free()
	await get_tree().process_frame


# ADR-2242: the headset client has one sign-in, its own key. It carries no development token.
func test_without_a_key_no_sign_in_is_made_up() -> void:
	var gs: Node3D = _scene()
	gs._nostr_secret_present = false
	for h: String in gs._auth_headers("https://h/api/x", "GET", ""):
		assert_false(h.begins_with("Authorization"), h)
	gs.free()


func test_a_standalone_headset_without_a_key_says_what_to_do() -> void:
	const Refusal := preload("res://scripts/refusal.gd")
	var was: bool = Refusal.standalone
	Refusal.standalone = true
	var gs: Node3D = _scene()
	gs._nostr_secret_present = false
	var said: String = gs._describe_write_failure(HTTPRequest.RESULT_SUCCESS, 401)
	assert_string_contains(said, "could not read or make its own key")
	assert_string_contains(said, "restart the app")
	assert_false(said.contains("VISIONCLAW_DEV_MODE"), "no wearer can set that")
	Refusal.standalone = was
	gs.free()


# A wearer of a standalone headset can set no environment variable.
func test_a_standalone_headset_the_room_refuses_without_a_key_is_told_what_to_do() -> void:
	const Refusal := preload("res://scripts/refusal.gd")
	var was: bool = Refusal.standalone
	Refusal.standalone = true
	var gs: Node3D = _scene()
	var hud := Told.new()
	gs.hud = hud
	gs._on_presence_kicked(4403, "")
	assert_eq(hud.said.size(), 1)
	assert_string_contains(hud.said[0], "restart the app")
	assert_false(hud.said[0].contains("XR_NOSTR_SECRET"), hud.said[0])
	Refusal.standalone = was
	hud.free()
	gs.free()
