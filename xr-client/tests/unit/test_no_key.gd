extends "res://addons/gut/test.gd"

# A key that cannot be read is no key: nothing signs in its place, and the wearer is told in words
# that carry nothing of it.

const Refusal := preload("res://scripts/refusal.gd")
const HeadsetConfig := preload("res://scripts/headset_config.gd")
const HudDecisions := preload("res://scripts/hud_decisions.gd")

const BAD := "0101010101010101010101010101010101010101010101010101010101zq"


class Told extends Node3D:
	signal decision_submitted(case_id: String, outcome: String)
	var said: Array[String] = []
	func flash_notice(text: String, _sec: float = 0.0) -> void:
		said.append(text)


class Room extends RefCounted:
	var joined: int = 0
	func close() -> void: pass
	func join(_url: String, _room: String, _name: String, _secret: String) -> void: joined += 1


var _was_env: String = ""
var _was_standalone: bool = false


func before_each() -> void:
	_was_env = OS.get_environment("XR_NOSTR_SECRET")
	_was_standalone = Refusal.standalone
	OS.set_environment("XR_NOSTR_SECRET", "")
	Refusal.standalone = false


func after_each() -> void:
	OS.set_environment("XR_NOSTR_SECRET", _was_env)
	Refusal.standalone = _was_standalone
	Refusal.key_fault = ""


func test_no_key_and_an_unreadable_key_give_no_signer() -> void:
	for secret: String in ["", BAD, "abc"]:
		assert_null(NostrAuth.create(secret), "nothing is signed with a made-up key")


func test_an_unreadable_key_given_is_named_and_not_quoted() -> void:
	OS.set_environment("XR_NOSTR_SECRET", BAD)
	assert_eq(HeadsetConfig.nostr_secret(false), "", "treated as no key")
	assert_true(Refusal.wearer_must_hear())
	assert_eq(Refusal.key_notice(), Refusal.BAD_KEY_GIVEN)
	assert_false(Refusal.key_notice().contains("zq") or Refusal.key_notice().contains("0101"))


func test_an_unreadable_kept_key_says_how_to_make_another() -> void:
	var path := "user://test_bad.key"
	var file := FileAccess.open(path, FileAccess.WRITE)
	file.store_string(BAD)
	file.close()
	assert_eq(HeadsetConfig.nostr_secret(true, path), "")
	assert_eq(Refusal.key_notice(), Refusal.BAD_KEY_KEPT)
	DirAccess.remove_absolute(path)


func test_without_a_key_the_decision_card_sends_nothing_and_says_so() -> void:
	var hud := Told.new()
	var card: Node = HudDecisions.new()
	card._hud = hud
	card._http_base = "https://h"
	card.request_pairing_code()
	assert_eq(hud.said.size(), 1)
	assert_string_contains(hud.said[0], "Nothing was sent")
	card.free()
	hud.free()


func test_without_a_key_the_room_is_not_knocked_at() -> void:
	Refusal.standalone = true
	var scene: Node3D = (load("res://scenes/GraphScene.tscn") as PackedScene).instantiate()
	var room := Room.new()
	var hud := Told.new()
	scene.hud = hud
	scene._presence_client = room
	scene._nostr_secret_hex = ""
	scene._connect_presence()
	assert_eq(room.joined, 0)
	assert_eq(hud.said.size(), 1)
	scene._nostr_secret_hex = "01".repeat(32)
	scene._connect_presence()
	assert_eq(room.joined, 1)
	hud.free()
	scene.free()
