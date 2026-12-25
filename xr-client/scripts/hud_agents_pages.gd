extends RefCounted

## Agents: who waits for the wearer first, then what the others are doing, in words.

const XRTheme := preload("res://scripts/xr_theme.gd")
const Widgets := preload("res://scripts/hud_widgets.gd")
const StateButton := preload("res://scripts/hud_state_button.gd")
const BackendCaps := preload("res://scripts/backend_caps.gd")
const ROW_FONT := 24
const ROW_H := 80
const BLOCKED := 2
const NO_WORD := 4
## Agent status (render_store.rs) → its place in the list. One that has said nothing for a while
## may be waiting for its user, so it comes after those that surely wait and before the rest.
const RANK := {BLOCKED: 0, NO_WORD: 1, 1: 2, 0: 3, 3: 4}

var summary: Label = null
var notice: Label = null
var list: VBoxContainer = null
var demo: StateButton = null
var glide: StateButton = null

var _w: Widgets = null
var _open_case: Callable
var _company: Callable
var _rows: Array = []
var _cases: Dictionary = {}


## `open_case` takes a case id and shows its card; `company` is hud.gd's.
func build(w: Widgets, open_case: Callable, company: Callable) -> Dictionary:
	_w = w
	_open_case = open_case
	_company = company
	return {"agents": _now(), "agent_options": _options()}


func _now() -> Control:
	var p := _w.page()
	summary = _w.line("", "")
	p.add_child(summary)
	var region: Array = _w.scroll_list(424)
	list = region[1]
	p.add_child(region[0])
	# Under the list, so that no row moves from under the hand when it comes or goes.
	notice = _w.line("", "The server keeps the last agents it heard of. They may have moved on or gone", Widgets.SMALL)
	notice.add_theme_color_override("font_color", XRTheme.AMBER)
	notice.visible = false
	p.add_child(notice)
	_refresh()
	return p


func _options() -> Control:
	var p := _w.page()
	glide = _w.state("Agents move to their work", "agent_offsets_toggle",
			"On, an agent glides to the node it works on. Off, it stays where the server puts it")
	glide.show_on(true)
	p.add_child(glide)
	demo = _w.state("Demonstration", _press_demo, "Six pretend agents work through the graph, for everyone connected")
	_w.gate(demo, BackendCaps.DEMO)
	demo.show_on(false)
	p.add_child(demo)
	return p


# It is seen by all, so it takes a second press unless nobody else is in the room.
func _press_demo() -> void:
	var whom: String = _company.call()
	if whom == "" or bool(_w.second_press.call(demo, "Press again: %s" % whom)):
		_w.emit.call("toggle_demo")


## How many surely wait for somebody: decisions asked for, and agents that are blocked.
func waiting() -> int:
	return _cases.size() + _rows.filter(func(r: Dictionary) -> bool: return int(r.get("status", 0)) == BLOCKED).size()


## `cases` is case id → what is asked.
func set_cases(cases: Dictionary) -> void:
	_cases = cases
	_refresh()


func set_notice(text: String) -> void:
	if notice.text != text:
		notice.text = text
		notice.visible = text != ""


## `rows` are [{id, name, status, target, task}] from the scene, which sends them only on change.
func set_roster(rows: Array) -> void:
	_rows = rows.duplicate()
	# Sorted by rank alone, in the order given within it, so that rows do not trade places.
	var order: Dictionary = {}
	for i: int in _rows.size():
		order[_rows[i]] = i
	_rows.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		var ra: int = RANK.get(int(a.get("status", 0)), 3)
		var rb: int = RANK.get(int(b.get("status", 0)), 3)
		return order[a] < order[b] if ra == rb else ra < rb)
	_refresh()


func _refresh() -> void:
	if list == null:
		return
	Widgets.clear(list)
	for id: String in _cases:
		var b := _row(str(_cases[id]) if str(_cases[id]) != "" else "A decision", "asks for your decision", _open_case.bind(id), "Opens the card. Nothing is decided by this press")
		b.show_value("⚠ Waits for you", true, XRTheme.AMBER)
		list.add_child(b)
	for r: Dictionary in _rows:
		list.add_child(_agent(r))
	var n: int = waiting()
	summary.text = "No agents are at work." if _rows.is_empty() and _cases.is_empty() else "%d agent%s, %s" % [
			_rows.size(), "" if _rows.size() == 1 else "s",
			"nobody waits for you" if n == 0 else "%d wait%s for you" % [n, "s" if n == 1 else ""]]
	_w.update_arrows.call_deferred()


func _agent(r: Dictionary) -> StateButton:
	var id: int = int(r.get("id", 0))
	var called: String = str(r.get("name", ""))
	if called == "":
		called = "Agent %d" % id
	var target: String = str(r.get("target", ""))
	var task: String = str(r.get("task", ""))
	var status: int = int(r.get("status", 0))
	var doing: String = "at “%s”" % target if target != "" else ""
	if status != NO_WORD and task != "":
		doing = task if doing == "" else "%s, %s" % [task, doing]
	elif status == NO_WORD:
		doing = "may be waiting for its user" + ("" if doing == "" else ", " + doing)
	var b := _row(called, doing if doing != "" else "nothing in hand", "teleport:%d" % id, "Go to %s" % called)
	match status:
		BLOCKED:
			b.show_value("⚠ Blocked", true, XRTheme.AMBER)
		NO_WORD:
			b.show_value(task if task != "" else "no word")
		1:
			b.show_value("Working")
		3:
			b.show_value("Done")
		_:
			b.show_value("Idle")
	return b


func _row(first: String, second: String, then: Variant, hint: String) -> StateButton:
	var b := _w.state("%s\n%s" % [_cut(first, 48), _cut(second, 48)], then, hint)
	b.custom_minimum_size.y = ROW_H
	b.clip_text = true
	b.add_theme_font_size_override("font_size", ROW_FONT)
	return b


static func _cut(text: String, most: int) -> String:
	var one: String = text.replace("\n", " ")
	return one if one.length() <= most else one.left(most - 1) + "…"
