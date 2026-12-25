extends "res://addons/gut/test.gd"
const XrPrefs := preload("res://scripts/xr_prefs.gd")
const HeadsetConfig := preload("res://scripts/headset_config.gd")

var CFG: String = XrPrefs.of_this_run("headset.test.cfg")
var KEY: String = XrPrefs.of_this_run("device.test.key")


func after_each() -> void:
	for p: String in [CFG, KEY]:
		if FileAccess.file_exists(p):
			DirAccess.remove_absolute(ProjectSettings.globalize_path(p))


func test_a_headset_without_an_environment_uses_its_own_settings() -> void:
	assert_eq(HeadsetConfig.value("XR_TEST_BACKEND_WS", "ws://localhost:4000", CFG), "ws://localhost:4000")
	var cfg := ConfigFile.new()
	cfg.set_value("headset", "test_backend_ws", " ws://headset.example:4000 ")
	cfg.save(CFG)
	assert_eq(HeadsetConfig.value("XR_TEST_BACKEND_WS", "x", CFG), "ws://headset.example:4000")
	OS.set_environment("XR_TEST_BACKEND_WS", "ws://env.example:4000")
	assert_eq(HeadsetConfig.value("XR_TEST_BACKEND_WS", "x", CFG), "ws://env.example:4000", "a launch configuration wins")
	OS.unset_environment("XR_TEST_BACKEND_WS")


func test_only_a_standalone_headset_makes_a_key_and_it_keeps_it() -> void:
	if OS.get_environment("XR_NOSTR_SECRET") != "":
		pending("a key is configured in this environment")
		return
	assert_eq(HeadsetConfig.nostr_secret(false, KEY), "")
	assert_false(FileAccess.file_exists(KEY))
	var first: String = HeadsetConfig.nostr_secret(true, KEY)
	assert_eq(first.length(), 64)
	assert_true(HeadsetConfig.nostr_secret(true, KEY) == first, "the same device tomorrow")


func test_the_refresh_rate_is_the_fastest_up_to_ninety() -> void:
	assert_eq(HeadsetConfig.pick_refresh_rate([72.0, 80.0, 90.0, 120.0]), 90.0)
	assert_eq(HeadsetConfig.pick_refresh_rate([60.0, 72.0]), 72.0)
	assert_eq(HeadsetConfig.pick_refresh_rate([]), 0.0)
