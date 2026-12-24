extends RefCounted

## Find: a node by its name, the agents' memory, and the graph query. GraphScene does the
## searching; memory_search.gd owns memory.

const XRTheme := preload("res://scripts/xr_theme.gd")
const Widgets := preload("res://scripts/hud_widgets.gd")
const Keyboard := preload("res://scripts/hud_keyboard.gd")
const StateButton := preload("res://scripts/hud_state_button.gd")
const BackendCaps := preload("res://scripts/backend_caps.gd")
const LIST_FONT := 24
const NAMES_AT_ONCE := 5

var name_status: Label = null
var name_list: VBoxContainer = null
var name_keyboard: Keyboard = null
var memory_status: Label = null
var memory_type: Button = null
var memory_presets: Array = []
var memory_hits: Array = []
var memory_keyboard: Keyboard = null
var scope_key: Button = null
## Where a typed question searches: "" is all of memory, else one namespace.
var scopes: Array = [""]
var scope_index: int = 0
var query_summary: Label = null
var query_count: Label = null
var query_vars: VBoxContainer = null
var query_run: Button = null
var query_edges: StateButton = null

var _w: Widgets = null
var _name_box: Control = null
var _names_shown: Array = []
var _memory_box: Control = null
var _preset_grid: GridContainer = null
var _hit_list: VBoxContainer = null
var _run: Callable
var _clear: Callable


func build(w: Widgets, run_query: Callable, clear_query: Callable) -> Dictionary:
	_w = w
	_run = run_query
	_clear = clear_query
	return {"find": _names(), "memory": _memory(), "query": _query()}


# --- by name --------------------------------------------------------------------------

func _names() -> Control:
	var p := _w.page()
	var box := _w.page()
	box.name = "Names"
	box.add_child(_w.button("Type a name…", open_name_keyboard, "Opens the keyboard. A part of the name is enough"))
	name_status = _w.line("The best-connected nodes. Press one to go to it.", "", Widgets.SMALL)
	name_status.add_theme_color_override("font_color", XRTheme.MUTED)
	box.add_child(name_status)
	name_list = _w.page(8)
	name_list.name = "NameList"
	box.add_child(name_list)
	box.add_child(_w.say("“go to …” or “find …” and the name"))
	p.add_child(box)
	_name_box = box
	name_keyboard = Keyboard.new()
	name_keyboard.name = "NameKeyboard"
	name_keyboard.setup("type a name", "Find →", "Looks for the name in the boxes shown")
	name_keyboard.visible = false
	name_keyboard.submitted.connect(func(text: String) -> void:
		_close_keyboards()
		_w.emit.call("find_name:%s" % text))
	name_keyboard.cancelled.connect(_close_keyboards)
	p.add_child(name_keyboard)
	return p


func open_name_keyboard() -> void:
	_name_box.visible = false
	name_keyboard.open()


## `rows` are [{id, label}]. Pressing one emits "find_go:<id>".
func set_names(status: String, rows: Array) -> void:
	if status == name_status.text and rows == _names_shown:
		return  # a button must not go from under a press for nothing
	_names_shown = rows.duplicate()
	name_status.text = status
	Widgets.clear(name_list)
	for r: Dictionary in rows.slice(0, NAMES_AT_ONCE):
		var b := _w.button(str(r["label"]), "find_go:%d" % int(r["id"]), "Go to %s" % str(r["label"]).left(60))
		b.alignment = HORIZONTAL_ALIGNMENT_LEFT
		b.clip_text = true
		b.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		b.add_theme_font_size_override("font_size", LIST_FONT)
		name_list.add_child(b)


# --- memory ---------------------------------------------------------------------------

func _memory() -> Control:
	var p := _w.page()
	var box := _w.page(8)
	box.name = "MemorySearch"
	memory_type = _w.button("Ask the agents' memory…", open_memory_keyboard, "Opens the keyboard for a question of your own")
	_w.gate(memory_type, BackendCaps.MEMORY_CLOUD)
	box.add_child(memory_type)
	memory_status = _w.line("Or press an example.", "What was asked and how it was answered", Widgets.SMALL)
	memory_status.name = "MemorySearchStatus"
	box.add_child(memory_status)
	var presets := _w.scroll_region(136)
	presets.name = "MemoryPresets"
	_preset_grid = _w.grid(2)
	(presets.get_meta("scroll") as ScrollContainer).add_child(_preset_grid)
	box.add_child(presets)
	var hits: Array = _w.scroll_list(264)
	(hits[0] as Control).name = "MemoryHits"
	_hit_list = hits[1]
	_hit_list.add_child(_w.label("Answers appear here.", "Press one to be shown where it is in the memory cloud"))
	box.add_child(hits[0])
	p.add_child(box)
	_memory_box = box
	scope_key = _w.button("", _next_scope, "Where to search: all of memory, or one namespace")
	memory_keyboard = Keyboard.new()
	memory_keyboard.name = "MemoryKeyboard"
	memory_keyboard.setup("type a question", "Search →", "Searches memory for what you typed", scope_key)
	memory_keyboard.visible = false
	# The keyboard has no "|" key, so it can part the namespace from the question.
	memory_keyboard.submitted.connect(func(text: String) -> void:
		_close_keyboards()
		_w.emit.call("memory_typed:%s|%s" % [str(scopes[scope_index]), text]))
	memory_keyboard.cancelled.connect(_close_keyboards)
	p.add_child(memory_keyboard)
	_show_scope()
	return p


func open_memory_keyboard() -> void:
	_memory_box.visible = false
	memory_keyboard.open()


func _close_keyboards() -> void:
	name_keyboard.visible = false
	_name_box.visible = true
	memory_keyboard.visible = false
	_memory_box.visible = true


func close_keyboards() -> void:
	_close_keyboards()


## Keeps the present choice when it is still offered.
func set_scopes(list: Array, default_index: int) -> void:
	var current: String = str(scopes[scope_index])
	scopes = list.duplicate() if not list.is_empty() else [""]
	var keep: int = scopes.find(current)
	scope_index = keep if keep > 0 else clampi(default_index, 0, scopes.size() - 1)
	_show_scope()


func _next_scope() -> void:
	scope_index = (scope_index + 1) % scopes.size()
	_show_scope()


func _show_scope() -> void:
	var ns: String = str(scopes[scope_index])
	scope_key.text = "In: %s" % ("all memory" if ns.is_empty() else ns)


func set_presets(labels: Array) -> void:
	Widgets.clear(_preset_grid)
	memory_presets.clear()
	for i: int in labels.size():
		var b := _list_button(str(labels[i]), "memory_preset:%d" % i, "Search memory: %s" % str(labels[i]))
		b.alignment = HORIZONTAL_ALIGNMENT_CENTER
		_preset_grid.add_child(b)
		memory_presets.append(b)
	_w.update_arrows.call_deferred()


## `hits` are [{line, row, has_position}]; row −1 is one outside the points drawn.
func set_hits(caption: String, hits: Array) -> void:
	memory_status.text = caption
	Widgets.clear(_hit_list)
	memory_hits.clear()
	for i: int in hits.size():
		var h: Dictionary = hits[i]
		var drawn: bool = int(h.get("row", -1)) >= 0
		var hint: String = "Shows you where it is in the memory cloud"
		if not drawn:
			hint = "Not among the points drawn; a hollow ring shows its place" if bool(h.get("has_position", false)) \
					else "The server has no place for this one"
		var b := _list_button(str(h.get("line", "")), "memory_hit:%d" % i, hint)
		b.add_theme_color_override("font_color", XRTheme.TEXT if drawn else XRTheme.MUTED)
		_hit_list.add_child(b)
		memory_hits.append(b)
	if hits.is_empty():
		_hit_list.add_child(_w.label("Nothing found. Try other words, or search all memory.", ""))
	_w.update_arrows.call_deferred()


func _list_button(text: String, action: String, hint: String) -> Button:
	var b := _w.button(text, action, hint)
	b.alignment = HORIZONTAL_ALIGNMENT_LEFT
	b.clip_text = true
	b.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	b.add_theme_font_size_override("font_size", LIST_FONT)
	return b


# --- query ----------------------------------------------------------------------------

func _query() -> Control:
	var p := _w.page()
	query_summary = _w.line("No query yet", "The pattern you are building")
	p.add_child(query_summary)
	query_count = _w.line("", "How many places in the graph fit the pattern so far")
	p.add_child(query_count)
	var vars: Array = _w.scroll_list(252)
	query_vars = vars[1]
	p.add_child(vars[0])
	query_edges = _w.state("Kind of edge", "query_edges", "Whether the edges must be of the same kind as those between the marked nodes, or may be any")
	p.add_child(query_edges)
	var r := _w.row()
	query_run = _w.button("Run the query", _run, "Finds every place that fits and lays the results out")
	_w.gate(query_run, BackendCaps.PATTERN_QUERY)
	r.add_child(query_run)
	r.add_child(_w.button("Clear", _clear, "Forgets the marked nodes and the results"))
	p.add_child(r)
	set_vars([])
	set_concrete_edges(false)
	return p


func set_concrete_edges(concrete: bool) -> void:
	query_edges.show_value("The same" if concrete else "Any")


func set_vars(rows: Array) -> void:
	Widgets.clear(query_vars)
	if rows.is_empty():
		query_vars.add_child(_w.prose("Mark two or more nodes: open a node's menu and choose Mark for query. "
				+ "The query then looks for other nodes joined in the same way.", 840.0, LIST_FONT))
	for r: Dictionary in rows:
		query_vars.add_child(_w.line("%s   %s" % [r.get("var", "?"), r.get("label", "")], "A marked node; its own menu takes the mark off"))
	_w.update_arrows.call_deferred()


## `count` < 0 is not known; `truncated` means the server stopped counting there.
func set_preview(summary: String, count: int, pending: bool, truncated: bool) -> void:
	query_summary.text = summary
	if pending:
		query_count.text = "Counting…"
	elif count < 0:
		query_count.text = ""
	else:
		query_count.text = "%s%d places fit" % ["At least " if truncated else "", count]


func hide_preview() -> void:
	query_summary.text = "No query yet"
	query_count.text = ""
