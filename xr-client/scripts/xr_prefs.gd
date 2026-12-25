extends RefCounted
## Used via `const XrPrefs := preload("res://scripts/xr_prefs.gd")` rather than
## a class_name, so a headless run with a stale global class cache still
## resolves it (see backend_caps.gd).

## Per-device XR preferences (ADR-2158 D6).
##
## `xr.cross_volume_links` is the one switch for every cross-volume link kind
## (ADR-2164 D7). It defaults to `OS.is_debug_build()`: on in the editor and
## debug exports, off in a release export. The operator's choice is stored in
## `user://xr_prefs.cfg`, section `xr`, under a key per build type, because a
## debug and a release install of one package share `user://`: a choice made in
## a dev build must never turn links on in a release build. Static helpers, no
## state; the `_`-prefixed variants take the build type and path explicitly so
## the tests can cover both build types headless.

const PATH := "user://xr_prefs.cfg"
const SECTION := "xr"
const KEY_DEBUG := "cross_volume_links_debug"
const KEY_RELEASE := "cross_volume_links_release"
## `xr.portal_walkthrough` (ADR-2166): walking the headset into a portal enters
## it. One key for both build types, off by default.
const KEY_WALKTHROUGH := "portal_walkthrough"
## `xr.splat_scene` (ADR-2170): show the Gaussian splat volume. Off by default until it
## has been measured on the headset; `XR_SPLATS=1` turns it on for a run.
const KEY_SPLATS := "splat_scene"
## `xr.merged_splat_scale` (ADR-2178): the viewer-scale multiplier of the merged splat
## space, over the stage's measured metres-per-unit. 1.0 by default.
const KEY_MERGED_SCALE := "merged_splat_scale"


# Every test copy on a machine shares `user://` (app_userdata/"VisionClaw XR")
# with the live client, so a GUT run that toggles links through GraphScene
# used to rewrite the operator's real preference. `path_override` redirects
# the public helpers; left empty, `path()` redirects on its own whenever the
# process is a GUT run, so no test can reach PATH even if it forgets to set it.
static var path_override: String = ""


## The file the public helpers read and write: `path_override` if set, else
## a file of this run under GUT, else PATH.
static func path() -> String:
	if not path_override.is_empty():
		return path_override
	return of_this_run("xr_prefs.cfg") if _under_gut() else PATH


const RUN_DIR := "visionclaw-xr-test"
static var _run_dir: DirAccess = null


## Where a test run keeps `file`: in a folder of that run alone, which goes when the run ends. Two
## runs at once shared one file in `user://`, and each read the servers the other had made up.
static func of_this_run(file: String) -> String:
	if _run_dir == null:
		sweep_runs(OS.get_temp_dir(), 86400)
		_run_dir = DirAccess.create_temp(RUN_DIR)
	return _run_dir.get_current_dir().path_join(file)


## Removes the folders in `parent` that test runs left when they were killed, `age` seconds ago or
## longer.
static func sweep_runs(parent: String, age: int) -> void:
	var dir := DirAccess.open(parent)
	for run: String in dir.get_directories() if dir != null else PackedStringArray():
		var left: String = parent.path_join(run)
		if not run.begins_with(RUN_DIR) or dir.is_link(left) \
				or Time.get_unix_time_from_system() - FileAccess.get_modified_time(left) < age:
			continue
		for file: String in DirAccess.get_files_at(left):
			DirAccess.remove_absolute(left.path_join(file))
		DirAccess.remove_absolute(left)


## True when GUT drives this process: the command-line runner is the main
## loop's script, or the editor panel's runner scene is the current scene.
static func _under_gut() -> bool:
	var loop := Engine.get_main_loop()
	if loop == null:
		return false
	var script: Script = loop.get_script() as Script
	if script != null and script.resource_path.begins_with("res://addons/gut/"):
		return true
	var tree := loop as SceneTree
	if tree != null and tree.current_scene != null:
		return tree.current_scene.scene_file_path.begins_with("res://addons/gut/")
	return false


## The switch for the running build type.
static func cross_volume_links() -> bool:
	return _read(OS.is_debug_build(), path())


## Store the switch for the running build type only.
static func set_cross_volume_links(on: bool) -> void:
	_write(OS.is_debug_build(), on, path())


static func _key_for(debug: bool) -> String:
	return KEY_DEBUG if debug else KEY_RELEASE


## Stored value for `debug`'s key, or the build default (`debug`) when the
## file, the key or a boolean value is absent. The other build type's key is
## never read.
static func _read(debug: bool, path: String) -> bool:
	var cfg := ConfigFile.new()
	var key := _key_for(debug)
	if cfg.load(path) != OK or not cfg.has_section_key(SECTION, key):
		return debug
	var v: Variant = cfg.get_value(SECTION, key)
	if typeof(v) == TYPE_BOOL:
		return v
	return debug


## Write `on` under `debug`'s key, keeping every other key in the file.
static func _write(debug: bool, on: bool, path: String) -> int:
	var cfg := ConfigFile.new()
	var _ignored := cfg.load(path)  # a missing file starts empty
	cfg.set_value(SECTION, _key_for(debug), on)
	return _save(cfg, path)


## Whether the headset entering a portal's box enters that space. Off by default.
static func portal_walkthrough() -> bool:
	var cfg := ConfigFile.new()
	if cfg.load(path()) != OK or not cfg.has_section_key(SECTION, KEY_WALKTHROUGH):
		return false
	var v: Variant = cfg.get_value(SECTION, KEY_WALKTHROUGH)
	return typeof(v) == TYPE_BOOL and v


static func set_portal_walkthrough(on: bool) -> int:
	var cfg := ConfigFile.new()
	var _ignored := cfg.load(path())
	cfg.set_value(SECTION, KEY_WALKTHROUGH, on)
	return _save(cfg, path())


## Whether the Gaussian splat volume is built (ADR-2170). Off by default: the stored
## choice, else the XR_SPLATS environment variable ("1", "true" or "on").
static func splat_scene() -> bool:
	var cfg := ConfigFile.new()
	if cfg.load(path()) == OK and cfg.has_section_key(SECTION, KEY_SPLATS):
		var v: Variant = cfg.get_value(SECTION, KEY_SPLATS)
		if typeof(v) == TYPE_BOOL:
			return v
	return OS.get_environment("XR_SPLATS").to_lower() in ["1", "true", "on"]


static func set_splat_scene(on: bool) -> int:
	var cfg := ConfigFile.new()
	var _ignored := cfg.load(path())
	cfg.set_value(SECTION, KEY_SPLATS, on)
	return _save(cfg, path())


## The merged splat space's scale multiplier (ADR-2178): the stored positive value,
## else 1.0.
static func merged_splat_scale() -> float:
	var cfg := ConfigFile.new()
	if cfg.load(path()) == OK and cfg.has_section_key(SECTION, KEY_MERGED_SCALE):
		var v: Variant = cfg.get_value(SECTION, KEY_MERGED_SCALE)
		if (typeof(v) == TYPE_FLOAT or typeof(v) == TYPE_INT) and is_finite(float(v)) and float(v) > 0.0:
			return float(v)
	return 1.0


static func set_merged_splat_scale(mult: float) -> int:
	var cfg := ConfigFile.new()
	var _ignored := cfg.load(path())
	cfg.set_value(SECTION, KEY_MERGED_SCALE, mult)
	return _save(cfg, path())


# --- ADR-2189 view preferences (headset-local; nothing here reads the desktop's
# deleted xr.* settings) ------------------------------------------------------
## Show › Labels & size: the ranked label budget (ADR-2188 D5) and node-label text scale.
const KEY_LABEL_BUDGET := "label_budget"
const KEY_LABEL_TEXT_SCALE := "label_text_scale"
## The wearer's own room size in metres (ADR-2271); without one the server's holds.
const KEY_ROOM_WIDTH := "room_width_m"
## Settings › Comfort: gaze-dwell time in ms (selection arbiter band 400–800) and haptics.
const KEY_DWELL_MS := "dwell_ms"
const KEY_HAPTICS := "haptics"
## Settings › Comfort: reduce motion and low-cost visuals, and the
## VisionClaw colour mode (Show › Colours: 0 domain, 1 community, 2 codescape).
const KEY_REDUCED_MOTION := "reduced_motion"
const KEY_LOW_COST := "low_cost_visuals"
## Settings › Comfort: the room behind the graph (ADR-2246). Off by default.
const KEY_PASSTHROUGH := "passthrough"
## Mute, on every page. Kept, so that a wearer who muted the headset finds it muted.
const KEY_MIC_MUTED := "mic_muted"
## Settings › Voice & beat: what a spoken command did is said aloud.
const KEY_SPOKEN_REPLIES := "spoken_replies"
const KEY_COLOUR_MODE := "colour_mode_visionclaw"


## The view preferences below are inert in a GUT run unless the test sets
## `path_override`: many tests press these toggles through GraphScene, and a value
## one test left in the shared test file must not change the next scene's defaults.
static func _view_prefs_live() -> bool:
	return not path_override.is_empty() or not _under_gut()


## Whether a stored value exists for `key` (a view preference the operator set).
static func has_value(key: String) -> bool:
	if not _view_prefs_live():
		return false
	var cfg := ConfigFile.new()
	return cfg.load(path()) == OK and cfg.has_section_key(SECTION, key)


## A stored number under `key`, else `fallback` (missing file, key or a non-number).
static func get_number(key: String, fallback: float) -> float:
	if not _view_prefs_live():
		return fallback
	var cfg := ConfigFile.new()
	if cfg.load(path()) == OK and cfg.has_section_key(SECTION, key):
		var v: Variant = cfg.get_value(SECTION, key)
		if typeof(v) == TYPE_INT or typeof(v) == TYPE_FLOAT:
			return float(v)
	return fallback


static func set_number(key: String, value: float) -> int:
	if not _view_prefs_live():
		return OK
	var cfg := ConfigFile.new()
	var _ignored := cfg.load(path())
	cfg.set_value(SECTION, key, value)
	return _save(cfg, path())


## A stored boolean under `key`, else `fallback`.
static func get_flag(key: String, fallback: bool) -> bool:
	if not _view_prefs_live():
		return fallback
	var cfg := ConfigFile.new()
	if cfg.load(path()) == OK and cfg.has_section_key(SECTION, key):
		var v: Variant = cfg.get_value(SECTION, key)
		if typeof(v) == TYPE_BOOL:
			return v
	return fallback


## Whether the headset starts muted: as it was left, not muted if Mute was never chosen, and muted
## when what was chosen cannot be read. Somebody who had muted it must not be heard because a
## file broke.
static func starts_muted() -> bool:
	return mute_is_a_guess() or get_flag(KEY_MIC_MUTED, false)


## Whether what was chosen about Mute cannot be read. A sound file without it is no such case.
static func mute_is_a_guess() -> bool:
	return _view_prefs_live() and _mute_unreadable_in(path())


# The client writes whole lines and always the section, so a file without one, or whose last line
# is only the beginning of a key, is damaged like one that does not parse.
static func _mute_unreadable_in(file: String) -> bool:
	if not FileAccess.file_exists(file):
		return false
	var cfg := ConfigFile.new()
	if cfg.load(file) != OK or not cfg.has_section(SECTION):
		return true
	if cfg.has_section_key(SECTION, KEY_MIC_MUTED):
		return typeof(cfg.get_value(SECTION, KEY_MIC_MUTED)) != TYPE_BOOL
	var text: String = FileAccess.get_file_as_bytes(file).get_string_from_ascii()
	var last: String = text.substr(text.rfind("\n") + 1).strip_edges()
	return KEY_MIC_MUTED in text or not (last == "" or "=" in last or last.begins_with("["))


# Written beside the old file and then put in its place, so that it cannot be cut short. A damaged
# one is not replaced by a sound one that has forgotten that the headset may have been muted.
static func _save(cfg: ConfigFile, file: String) -> int:
	if typeof(cfg.get_value(SECTION, KEY_MIC_MUTED, "")) != TYPE_BOOL and _mute_unreadable_in(file):
		cfg.set_value(SECTION, KEY_MIC_MUTED, true)
	var beside: String = file + ".new"
	var err: int = cfg.save(beside)
	return err if err != OK else DirAccess.rename_absolute(beside, file)


static func set_flag(key: String, on: bool) -> int:
	if not _view_prefs_live():
		return OK
	var cfg := ConfigFile.new()
	var _ignored := cfg.load(path())
	cfg.set_value(SECTION, key, on)
	return _save(cfg, path())
