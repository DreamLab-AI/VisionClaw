extends RefCounted
## The numeric physics settings as the server defines them, from `data/physics_fields.json`: the
## document the Rust table (`physics_fields::PHYSICS_FIELDS`) emits and the desktop panel loads
## too. Ranges, steps and defaults are read from here and typed in nowhere else.

const DOC_PATH := "res://data/physics_fields.json"

static var _rows: Dictionary = {}      # wire name -> row
static var _modes: Array[String] = []


static func _load() -> void:
	if not _rows.is_empty():
		return
	var doc: Variant = JSON.parse_string(FileAccess.get_file_as_string(DOC_PATH))
	if typeof(doc) != TYPE_DICTIONARY:
		push_error("PhysicsFields: %s is not a JSON object" % DOC_PATH)
		return
	for r: Dictionary in doc["fields"]:
		_rows[String(r["path"])] = r
	for m: Variant in doc["layoutModes"]:
		_modes.append(String(m))


static func row(path: String) -> Dictionary:
	_load()
	return _rows.get(path, {})


static func default_of(path: String) -> float:
	return float(row(path).get("default", 0.0))


## What a plain on/off button stores for "on".
static func on_value(path: String) -> float:
	return float(row(path).get("on", 1.0))


## The layout modes the server stores, in the desktop panel's order.
static func layout_modes() -> Array[String]:
	_load()
	return _modes


## `value` held inside what a control offers. `from` is the stored value: when that lies outside
## (the server allows it), the range reaches out to it, so a press never throws the value back.
static func held(path: String, value: float, from: float) -> float:
	var r: Dictionary = row(path)
	return clampf(value, minf(float(r["min"]), from), maxf(float(r["max"]), from))


## The value one press of -/+ gives: one step of the desktop's slider.
static func stepped(path: String, current: float, direction: int) -> float:
	return held(path, current + float(row(path)["step"]) * float(signi(direction)), current)
