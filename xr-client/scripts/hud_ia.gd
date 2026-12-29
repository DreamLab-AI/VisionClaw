extends RefCounted

## How the panel is divided (ADR-2189). The desktop's seven sections come from `data/ia.json`,
## which `client/scripts/emit-settings-manifest.ts` generates from the settings registry; never
## edit it by hand. A headset shows a few controls to somebody who stands in the graph, so it has
## places of its own, and each of its pages names the sections its controls belong to.
##
## Two levels at most: a place on the tab bar, then a page on the rail beside it.

const IA_PATH := "res://data/ia.json"

## The seven section ids in their fixed order (ADR-2189 §1).
const SECTION_IDS: Array[String] = ["layers", "explore", "encode", "layout", "look", "agents", "system"]

## Used when ia.json is missing or malformed, so the headset still has its menus.
## `test_hud_ia.gd` checks this against the committed ia.json.
const FALLBACK_SECTIONS: Array = [
	{"id": "layers", "label": "Layers", "hotkey": "1"},
	{"id": "explore", "label": "Explore", "hotkey": "2"},
	{"id": "encode", "label": "Encode", "hotkey": "3"},
	{"id": "layout", "label": "Layout", "hotkey": "4"},
	{"id": "look", "label": "Look", "hotkey": "5"},
	{"id": "agents", "label": "Agents & Governance", "hotkey": "6"},
	{"id": "system", "label": "System", "hotkey": "7"},
]
const FALLBACK_SCOPES: Dictionary = {
	"shared": "Changes the layout for everyone",
	"server": "Saved on the server for every viewer",
	"browser": "This browser only",
}

## The headset's places (ADR-2189, amended for the headset): what the wearer wants to do, in plain
## words, each with the pages on its rail. `sections` names the desktop sections whose controls a
## page holds, so that the one can be found from the other; every section is covered
## (`tests/unit/test_hud_ia.gd`).
const PLACES: Array[Dictionary] = [
	{"id": "show", "label": "Show", "hint": "What is in view, and how it looks", "pages": [
		{"page": "view", "label": "In view", "sections": ["layers"]},
		{"page": "boxes", "label": "Boxes", "sections": ["layers"]},
		{"page": "colours", "label": "Colours", "sections": ["encode", "layers"]},
		{"page": "sizes", "label": "Labels & size", "sections": ["encode", "look"]},
		{"page": "legend", "label": "Legend", "sections": ["encode"]},
	]},
	{"id": "find", "label": "Find", "hint": "A node by its name, the agents' memory, or a query", "pages": [
		{"page": "find", "label": "By name", "sections": ["explore"]},
		{"page": "memory", "label": "Memory", "sections": ["explore"]},
		{"page": "query", "label": "Query", "sections": ["explore"]},
		{"page": "questions", "label": "Questions", "sections": ["explore"]},  # only where the server has them
	]},
	{"id": "agents", "label": "Agents", "hint": "What the agents do, and which of them waits for you", "pages": [
		{"page": "agents", "label": "Now", "sections": ["agents"]},
		{"page": "agent_options", "label": "Options", "sections": ["agents"]},
	]},
	{"id": "room", "label": "Room", "hint": "Who is here, and other rooms to join", "pages": [
		{"page": "room", "label": "Room", "sections": ["system"]},
	]},
	{"id": "layout", "label": "Layout", "hint": "How the graph is laid out, for everyone", "pages": [
		{"page": "arrange", "label": "Arrange", "sections": ["layout"]},
		{"page": "shape", "label": "Shape", "sections": ["layout"]},
		{"page": "forces", "label": "Forces", "sections": ["layout"]},
	]},
	{"id": "settings", "label": "Settings", "hint": "Comfort, voice, the server and help", "pages": [
		{"page": "comfort", "label": "Comfort", "sections": ["look", "system"]},
		{"page": "voice", "label": "Voice & beat", "sections": ["system"]},
		{"page": "server", "label": "Server", "sections": ["system"]},
		{"page": "help", "label": "Help", "sections": ["system"]},
		{"page": "about", "label": "About", "sections": ["system"]},
	]},
]


## The place with this id, or {}.
static func place(id: String) -> Dictionary:
	for p: Dictionary in PLACES:
		if p["id"] == id:
			return p
	return {}


## The id of the place that holds page `page_id`, or "".
static func place_of(page_id: String) -> String:
	for p: Dictionary in PLACES:
		for e: Dictionary in p["pages"]:
			if e["page"] == page_id:
				return p["id"]
	return ""


## Every page id, in the order of tabs and rails.
static func page_ids() -> Array[String]:
	var out: Array[String] = []
	for p: Dictionary in PLACES:
		for e: Dictionary in p["pages"]:
			out.append(e["page"])
	return out


## Where the things on a page are on the desktop, as "Encode, Look". `sections` are load_doc's.
static func on_desktop(entry: Dictionary, sections: Array) -> String:
	var names := PackedStringArray()
	for s: Dictionary in sections:
		if s["id"] in entry["sections"]:
			names.append(s["label"])
	return ", ".join(names)


## Parse an ia.json document. Returns {"ok", "error", "sections", "scopes"}, where
## each section is {"id", "label", "hotkey", "subsections": Array[String]}. On any
## problem `ok` is false and the fallback sections and scopes are returned.
static func load_doc(path: String = IA_PATH) -> Dictionary:
	var fallback := {"ok": false, "error": "", "sections": _fallback_sections(), "scopes": FALLBACK_SCOPES.duplicate()}
	if not FileAccess.file_exists(path):
		fallback["error"] = "missing %s" % path
		return fallback
	var parsed: Variant = JSON.parse_string(FileAccess.get_file_as_string(path))
	if not (parsed is Dictionary) or not (parsed.get("sections") is Array):
		fallback["error"] = "%s is not an IA document" % path
		return fallback
	var sections: Array = []
	for s: Variant in parsed["sections"]:
		if not (s is Dictionary):
			continue
		var subs: Array[String] = []
		for sub: Variant in s.get("subsections", []):
			if sub is Dictionary:
				subs.append(str(sub.get("label", "")))
		sections.append({"id": str(s.get("id", "")), "label": str(s.get("label", "")),
			"hotkey": str(s.get("hotkey", "")), "subsections": subs})
	var ids: Array[String] = []
	for s: Dictionary in sections:
		ids.append(s["id"])
	if ids != SECTION_IDS:
		fallback["error"] = "%s sections %s are not the seven of ADR-2189" % [path, str(ids)]
		return fallback
	var scopes: Dictionary = FALLBACK_SCOPES.duplicate()
	if parsed.get("scopes") is Dictionary:
		for k: String in FALLBACK_SCOPES:
			if parsed["scopes"].has(k):
				scopes[k] = str(parsed["scopes"][k])
	return {"ok": true, "error": "", "sections": sections, "scopes": scopes}


static func _fallback_sections() -> Array:
	var out: Array = []
	for s: Dictionary in FALLBACK_SECTIONS:
		var d: Dictionary = s.duplicate()
		d["subsections"] = [] as Array[String]
		out.append(d)
	return out
