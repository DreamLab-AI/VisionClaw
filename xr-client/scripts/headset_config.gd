extends RefCounted

## Where a headset that runs on its own finds what a desktop launch passes in the
## environment (ADR-2242). An Android app has no environment to set, so:
##
## - addresses and names: the environment, else `user://headset.cfg`, section `headset`,
##   under the variable's name in lower case without `XR_` (`backend_ws`, `room_urn`, ...);
## - the key: the environment, else, on Android only, a key made on the headset the first
##   time and kept in the app's private storage. It is the device's own identity: it holds no
##   role until the owner gives it one or pairs it.
##
## Nothing here is ever part of the build.

const Refusal := preload("res://scripts/refusal.gd")
const XrPrefs := preload("res://scripts/xr_prefs.gd")
const PATH := "user://headset.cfg"
const SECTION := "headset"
const KEY_PATH := "user://device.key"
const REFRESH_HZ: float = 90.0


## What the wearer chose on the panel since the app started, by variable name. It comes before
## the environment, which is how a server chosen there can replace the one launched with. ""
## is "none", whatever the environment or the file says.
static var chosen: Dictionary = {}


## The settings file; a test run has its own.
static func file() -> String:
	return XrPrefs.of_this_run("headset.cfg") if XrPrefs._under_gut() else PATH


## The value of environment variable `name`, else the headset's own setting, else `fallback`.
static func value(name: String, fallback: String = "", path: String = file()) -> String:
	if chosen.has(name):
		return str(chosen[name]) if str(chosen[name]) != "" else fallback
	var env: String = OS.get_environment(name)
	if env != "":
		return env
	var cfg := ConfigFile.new()
	if cfg.load(path) != OK:
		return fallback
	var kept: String = str(cfg.get_value(SECTION, name.trim_prefix("XR_").to_lower(), "")).strip_edges()
	return kept if kept != "" else fallback


## This headset's signing secret, or "" when there is none that can be read (`Refusal.key_fault`
## then says why). A key written in `headset.cfg` is not read: a secret does not belong in a
## settings file.
static func nostr_secret(android: bool = OS.has_feature("android"), key_path: String = KEY_PATH) -> String:
	Refusal.key_fault = ""
	var env: String = OS.get_environment("XR_NOSTR_SECRET").strip_edges()
	if env != "":
		if NostrAuth.is_key(env):
			return env
		Refusal.key_fault = "given"
		return ""
	if not android:
		return ""
	var kept: String = str(NostrAuth.device_secret(ProjectSettings.globalize_path(key_path)))
	if kept == "" and FileAccess.file_exists(key_path):
		Refusal.key_fault = "kept"
	return kept


## The fastest rate on offer up to `want`; 0 when there is nothing to choose from.
static func pick_refresh_rate(offered: Array, want: float = REFRESH_HZ) -> float:
	var best: float = 0.0
	for r: Variant in offered:
		if float(r) <= want + 0.5 and float(r) > best:
			best = float(r)
	return best
