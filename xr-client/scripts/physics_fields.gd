extends RefCounted
## The numeric physics settings as the server defines them, from `data/physics_fields.json`: the
## document the Rust table (`physics_fields::PHYSICS_FIELDS`) emits and the desktop panel loads
## too. Ranges, steps and defaults are read from here and typed in nowhere else.

const DOC_PATH := "res://data/physics_fields.json"
## The reach left in rounding: a stored number has seven figures.
const ROUNDING := 1e-6

static var _rows: Dictionary = {}      # wire name -> row
static var _modes: Array[String] = []
static var _spread: Dictionary = {}
static var _motion: Dictionary = {}
static var _defaults: Dictionary = {}  # wire name -> value, switches and choices too


static func _load() -> void:
	if not _rows.is_empty():
		return
	var doc: Variant = JSON.parse_string(FileAccess.get_file_as_string(DOC_PATH))
	if typeof(doc) != TYPE_DICTIONARY:
		push_error("PhysicsFields: %s is not a JSON object" % DOC_PATH)
		return
	for r: Dictionary in doc["fields"]:
		_rows[String(r["path"])] = r
	_defaults = doc["defaults"]
	_spread = doc["spread"]
	_motion = doc["motion"]
	for m: Variant in doc["layoutModes"]:
		_modes.append(String(m))


static func row(path: String) -> Dictionary:
	_load()
	return _rows.get(path, {})


static func default_of(path: String) -> float:
	return float(row(path).get("default", 0.0))


## Whether the switch `path` ships on.
static func ships_on(path: String) -> bool:
	_load()
	return bool(_defaults.get(path, false))


## The number that acts for the stored one: in some layout modes a 0 stands for the mode's own.
static func acting(path: String, stored: float, mode: String) -> float:
	return stored if stored > 0.0 else float(row(path).get("zeroIs", {}).get(mode, stored))


## The setting's name and what it does, in the desktop panel's words.
static func label(path: String) -> String:
	return String(row(path).get("label", path))


static func description(path: String) -> String:
	return String(row(path).get("description", ""))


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


## One press of Spread from the numbers in `stored` (wire name -> value): the numbers to write, or
## nothing. The rule and its ratios are the server's (`physics_fields::SPREAD`), and the desktop's dial
## has them too (`spread.ts`): each number is multiplied by its ratio and never put on a curve. When
## one would pass its end the press is refused for all of them; one stored beyond an end may only come
## back; a repulsion of 0 has no ratio.
## `trail` is the caller's memory of its presses: the opposite press writes the very numbers the last
## one started from, unless somebody has written others since. The server keeps 32 bits, so dividing
## again would miss the last figure now and then.
static func spread_press(stored: Dictionary, lin_log: bool, direction: int, trail: Array = []) -> Dictionary:
	_load()
	if not trail.is_empty():
		var last: Dictionary = trail.back()
		if last["lin_log"] != lin_log or not _same_32(last["to"], stored):
			trail.clear()
		elif last["direction"] == -direction:
			return trail.pop_back()["from"]
	var from: Dictionary = {}
	var to: Dictionary = {}
	for p: Dictionary in _spread["parts"]:
		if p.has("linLog") and bool(p["linLog"]) != lin_log:
			continue
		var path: String = String(p["path"])
		var at: float = float(stored[path])
		if at <= 0.0:
			if p.has("from"):
				return {}
			continue
		var r: Dictionary = row(path)
		from[path] = at
		to[path] = at * pow(float(p["turn"]), signf(direction) / float(_spread["presses"]))
		var low: float = minf(float(p.get("from", r["min"])), at)
		var high: float = maxf(float(p.get("to", r["max"])), at)
		if to[path] < low * (1.0 - ROUNDING) or to[path] > high * (1.0 + ROUNDING):
			return {}
	trail.append({"direction": direction, "lin_log": lin_log, "from": from, "to": to})
	return to


## One press of Motion from the numbers in `stored`: the numbers to write, or nothing. The rule and
## its ranges are the server's (`physics_fields::MOTION`), and the desktop's dial has them too
## (`motion.ts`): each number moves by that share of its own range. The press is refused when the
## number that sets the pace (the speed with adaptive speed on, else the damping) would pass its end;
## another stays at its end. One beyond an end may only come back, and `trail` lets the opposite
## press write the very numbers the last one started from.
static func motion_press(stored: Dictionary, adaptive: bool, direction: int, trail: Array = []) -> Dictionary:
	_load()
	if not trail.is_empty():
		var last: Dictionary = trail.back()
		if last["adaptive"] != adaptive or not _same_32(last["to"], stored):
			trail.clear()
		elif last["direction"] == -direction:
			return trail.pop_back()["from"]
	var from: Dictionary = {}
	var to: Dictionary = {}
	for p: Dictionary in _motion["parts"]:
		var path: String = String(p["path"])
		var at: float = float(stored[path])
		var span: float = float(p["to"]) - float(p["from"])
		var next: float = at + signf(direction) / float(_motion["presses"]) * span
		var low: float = minf(minf(float(p["from"]), float(p["to"])), at)
		var high: float = maxf(maxf(float(p["from"]), float(p["to"])), at)
		if p.has("adaptive") and bool(p["adaptive"]) == adaptive:
			if next < low - ROUNDING * absf(span) or next > high + ROUNDING * absf(span):
				return {}
		else:
			next = clampf(next, low, high)
		from[path] = at
		to[path] = next
	trail.append({"direction": direction, "adaptive": adaptive, "from": from, "to": to})
	return to


## Where the Motion dial stands, 0 to 1: the place of the number that sets the pace.
static func motion_at(adaptive: bool, speed: float, damping: float) -> float:
	_load()
	for p: Dictionary in _motion["parts"]:
		if p.has("adaptive") and bool(p["adaptive"]) == adaptive:
			var at: float = speed if adaptive else damping
			return clampf((at - float(p["from"])) / (float(p["to"]) - float(p["from"])), 0.0, 1.0)
	return NAN


static func _same_32(written: Dictionary, stored: Dictionary) -> bool:
	for path: String in written:
		var pair := PackedFloat32Array([written[path], stored[path]])
		if pair[0] != pair[1]:
			return false
	return true
