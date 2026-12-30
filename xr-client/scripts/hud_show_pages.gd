extends RefCounted

## Show: what is in view, the boxes, what colours mean, labels and sizes, and the legend.
## GraphScene owns every value; the setters here only write it down.

const OverviewLod := preload("res://scripts/overview_lod.gd")
const XRTheme := preload("res://scripts/xr_theme.gd")
const Widgets := preload("res://scripts/hud_widgets.gd")
const StateButton := preload("res://scripts/hud_state_button.gd")
const Legend := preload("res://scripts/hud_legend.gd")
const BOXES: Array[StringName] = [&"knowledge", &"ontology", &"codescape"]
const POPULATIONS: Array = [["knowledge", "Knowledge"], ["ontology", "Ontology"], ["agent", "Agents"]]
const ROUTE_FONT := 22
const ROOM_HINT := "How wide the graph is after Enter, on this headset. Others keep theirs"

var types: Dictionary = {}          # population → StateButton
var memory: StateButton = null
var memory_colour: StateButton = null
var route: Label = null
var room_value: Label = null
var boxes: Dictionary = {}          # box id → {show, focus, front, enter}
var links: StateButton = null
var splat: StateButton = null
var splat_enter: Button = null
var merge_row: HBoxContainer = null
var merge: Button = null
var scale_down: Button = null
var scale_up: Button = null
var colour: StateButton = null
var hulls: StateButton = null
var threshold_value: Label
var hide_filtered: StateButton
var nodes_line: Label
var quality: StateButton = null
var cycles: StateButton = null
var labels_value: Label = null
var text_value: Label = null
var node_value: Label = null
var edge_value: Label = null
var edge_line: Label = null

var _w: Widgets = null
var _states: Dictionary = {}
var _focused: StringName = &"knowledge"
var _splat_entered: bool = false


func build(w: Widgets) -> Dictionary:
	_w = w
	return {"view": _view(), "boxes": _boxes(), "colours": _colours(), "sizes": _sizes(), "legend": Legend.build(w)}


func _view() -> Control:
	var p := _w.page()
	p.add_child(_w.header("Populations"))
	var g := _w.grid(2)
	for spec: Array in POPULATIONS:
		var key: String = spec[0]
		var b := _w.state(spec[1], func() -> void: _flip_type(key), "Show or hide every node of this kind")
		b.show_on(true)
		types[key] = b
		g.add_child(b)
	memory = _w.state("Memory cloud", "memory_cloud_toggle", "The agents' memory as a cloud of points; point at one to read its key")
	memory.show_on(false)
	g.add_child(memory)
	p.add_child(g)
	route = _w.line("", "How far the desktop's route through memory and this one agree", ROUTE_FONT)
	route.name = "MemoryRouteStats"
	route.visible = false
	p.add_child(route)
	var room := _w.stepper("RoomSizeRow", "room_size", "Room size", ROOM_HINT)
	room_value = room.get_node("Value")
	p.add_child(room)
	p.add_child(_w.say("“show ontology”, “hide agents”, “show memory”, “hide labels”"))
	return p


func _flip_type(key: String) -> void:
	var b: StateButton = types[key]
	b.show_on(not b.on)
	_w.emit.call("type_toggle:%s:%d" % [key, 1 if b.on else 0])


func _boxes() -> Control:
	var p := _w.page()
	for id: StringName in BOXES:
		var r := _w.row("Box_%s" % id)
		var show_b := _w.state(String(id).capitalize(), "volume_toggle:%s" % id, "Show or hide this box. A hidden box costs nothing to draw")
		show_b.size_flags_stretch_ratio = 2.6
		var focus := _w.state("Focus", "volume_focus:%s" % id, "Fit view and the Layout place work on the box in focus")
		focus.size_flags_stretch_ratio = 1.5
		var front := _w.button("To front", "volume_front:%s" % id, "Bring this box in front of you; the one there takes its place")
		var enter := _w.button("Enter", func() -> void: _enter(id), "Stand inside this box. Back or Leave takes you out")
		for b: Button in [show_b, focus, front, enter]:
			r.add_child(b)
		p.add_child(r)
		boxes[id] = {"show": show_b, "focus": focus, "front": front, "enter": enter}
	links = _w.state("Links between boxes", "cross_links_toggle", "Lines from code to the ideas it carries out, and between knowledge and ontology")
	links.show_on(false)
	p.add_child(links)
	var r2 := _w.row("SplatRow")
	splat = _w.state("Scanned scene", "splat_toggle", "A real place captured from photographs (a Gaussian splat)")
	splat.name = "SplatToggle"
	splat.show_on(false)
	r2.add_child(splat)
	splat_enter = _w.button("Enter", func() -> void: _w.emit.call("splat_leave" if _splat_entered else "splat_enter"),
			"Stand inside the scanned scene; the boxes become doors")
	splat_enter.size_flags_horizontal = Control.SIZE_FILL
	splat_enter.custom_minimum_size.x = 160
	r2.add_child(splat_enter)
	p.add_child(r2)
	merge_row = _w.row("MergeRow")
	merge = _w.button("Put the ontology inside it", "splat_merge", "Walk the scanned scene at life size, with the ontology in it")
	merge_row.add_child(merge)
	scale_down = _w.button("−", "splat_scale_down", "Make the scene smaller around you")
	scale_up = _w.button("+", "splat_scale_up", "Make the scene larger around you")
	for b: Button in [scale_down, scale_up]:
		b.size_flags_horizontal = Control.SIZE_FILL
		b.custom_minimum_size.x = Widgets.BTN_H + 8
		merge_row.add_child(b)
	p.add_child(merge_row)
	p.add_child(_w.say("“next box”, “switch to ontology”"))
	set_boxes(_focused, {})
	set_splat({})
	return p


func _enter(id: StringName) -> void:
	_w.emit.call("volume_leave" if bool(_states.get(id, {}).get("entered", false)) else "volume_enter:%s" % id)


func _colours() -> Control:
	var p := _w.page()
	colour = _w.state("Colour nodes by", "color_mode_toggle", "By subject area, by community, or with Codescape's own colours. Press for the next")
	hulls = _w.state("Cluster hulls", "hulls_cycle", "Clear shells round the server's clusters or communities. Press for the next")
	memory_colour = _w.state("Colour memory by", "memory_cloud_colour", "By namespace, source or age. Press for the next")
	quality = _w.state("Quality filter", func() -> void: _flip_quality(), "Grey pages below the minimum quality score. Unscored pages pass the score check")
	quality.name = "QualityFilterToggle"
	quality.show_on(false)
	var threshold := _w.stepper("ThresholdRow", "threshold", "Minimum quality", "Raise to filter more scored pages when Quality filter is on")
	threshold_value = threshold.get_node("Value")
	hide_filtered = _w.state("Hide filtered nodes", "hide_filtered", "Remove greyed nodes and their edges from this view")
	hide_filtered.show_on(false)
	nodes_line = _w.line("Nodes drawn: 0", "Across visible boxes", Widgets.SMALL)
	var r := _w.row("CyclesRow")
	cycles = _w.state("Highlight cycles", "cycles_toggle", "Lights nodes that lead back to themselves, such as a loop of subclasses, and dims the rest")
	cycles.show_on(false)
	r.add_child(cycles)
	var again := _w.button("Look again", "cycles_refresh", "Asks the server for the cycles anew after the graph has changed")
	again.size_flags_horizontal = Control.SIZE_FILL
	again.custom_minimum_size.x = 190
	r.add_child(again)
	var switches := _w.grid(2)
	switches.add_child(quality)
	switches.add_child(hide_filtered)
	for c: Control in [colour, hulls, memory_colour, switches, threshold, nodes_line, r]:
		p.add_child(c)
	set_visual_modes(0, 0)
	set_memory(false, "", "Namespace")
	return p


func _flip_quality() -> void:
	quality.show_on(not quality.on)
	_w.emit.call("quality_filter:%d" % (1 if quality.on else 0))


func _sizes() -> Control:
	var p := _w.page()
	for spec: Array in [
			["LabelBudgetRow", "label_budget", "Overview labels", "How many names are shown; those you select come on top"],
			["TextSizeRow", "label_text", "Label size", "The size of the names in the scene"],
			["NodeSizeRow", "node_size", "Node size", "The size of the nodes"],
			["EdgesRow", "edges", "Edge budget", "Per box, strongest first. Above %s may lower frame rate" % OverviewLod.edge_budget_text(OverviewLod.EDGE_DEFAULT)]]:
		p.add_child(_w.stepper(spec[0], spec[1], spec[2], spec[3]))
	labels_value = p.get_node("LabelBudgetRow/Value")
	text_value = p.get_node("TextSizeRow/Value")
	node_value = p.get_node("NodeSizeRow/Value")
	edge_value = p.get_node("EdgesRow/Value")
	edge_line = _w.line("Every edge is drawn.", "The rest had no room in the headset's budget, or an end that is not shown", Widgets.SMALL)
	edge_line.add_theme_color_override("font_color", XRTheme.MUTED)
	p.add_child(edge_line)
	p.add_child(_w.say("“show labels”, “hide labels”"))
	return p


# --- what GraphScene reports ----------------------------------------------------------

func set_type(key: String, is_on: bool) -> void:
	(types[key] as StateButton).show_on(is_on)


## `status` is the cloud's own line ("Memory: 6000", "Memory: Locked", …).
func set_memory(is_on: bool, status: String, mode: String) -> void:
	memory.show_on(is_on, status.trim_prefix("Memory: ") if status not in ["", "Memory: Off"] else "")
	memory_colour.show_value(mode)


func set_route(text: String) -> void:
	route.text = text
	route.visible = text != ""


func set_boxes(focused: StringName, states: Dictionary) -> void:
	_states = states
	_focused = focused
	for id: StringName in boxes:
		var st: Dictionary = states.get(id, {})
		var b: Dictionary = boxes[id]
		if st.has("name"):
			(b["show"] as StateButton).text = str(st["name"])
		var offline: bool = st.has("online") and not bool(st["online"])
		var shown: bool = bool(st.get("shown", true))
		(b["show"] as StateButton).show_on(shown, "Hidden" if not shown else ("No server" if offline else "Shown"))
		(b["focus"] as StateButton).show_on(id == focused, "Yes" if id == focused else "No")
		(b["enter"] as Button).text = "Leave" if bool(st.get("entered", false)) else "Enter"


func set_links(is_on: bool) -> void:
	links.show_on(is_on)


func set_splat(st: Dictionary) -> void:
	var enabled: bool = bool(st.get("enabled", false))
	var available: bool = bool(st.get("available", false))
	var failure: String = str(st.get("failure", ""))
	var merged: bool = bool(st.get("merged", false))
	_splat_entered = bool(st.get("entered", false))
	var word: String = ""
	if enabled and failure != "":
		word = "On, but it did not load"
	elif enabled and not available:
		word = "On, loading…"
	splat.show_on(enabled, word)
	splat.set_meta(Widgets.HINT_META, "The scene did not load: %s. Turn it off and on to try again" % failure if failure != "" \
			else str(splat.get_meta(Widgets.HINT_BASE_META)))
	splat_enter.visible = enabled
	splat_enter.disabled = not available or merged
	splat_enter.text = "Leave" if _splat_entered else "Enter"
	merge_row.visible = enabled and available and bool(st.get("stageable", false))
	merge.disabled = _splat_entered
	var mult: String = str(snappedf(float(st.get("scale_mult", 1.0)), 0.01)).trim_suffix(".0")
	merge.text = "Leave it (size ×%s)" % mult if merged else "Put the ontology inside it (size ×%s)" % mult
	scale_down.disabled = not merged
	scale_up.disabled = not merged


func set_visual_modes(mode: int, hull_source: int, hull_count: int = -1) -> void:
	colour.show_value(["Domain", "Community", "Codescape"][clampi(mode, 0, 2)])
	var face: String = ["☐ Off", "☑ Clusters", "☑ Communities"][clampi(hull_source, 0, 2)]
	if hull_source > 0 and hull_count >= 0:
		face += " (%d)" % hull_count
	hulls.show_value(face, hull_source > 0)


func set_cycles(is_on: bool, pending: bool, count: int) -> void:
	cycles.show_on(is_on, "Looking…" if pending else ("%d nodes" % count if is_on else ""))


func set_labels(budget: int, text_scale: float) -> void:
	labels_value.text = "%d" % budget
	text_value.text = "%d %%" % roundi(text_scale * 100.0)


func set_room_size(words: String) -> void:
	room_value.text = words


func set_filter_values(threshold: float, hide: bool, drawn: int) -> void:
	threshold_value.text = "%.2f" % threshold
	hide_filtered.show_on(hide)
	nodes_line.text = "Nodes drawn: %d" % drawn


func set_sizes(node_factor: float, edge_budget: int) -> void:
	node_value.text = "%d %%" % roundi(node_factor * 100.0)
	edge_value.text = OverviewLod.edge_budget_text(edge_budget)


func set_edge_line(text: String) -> void:
	edge_line.text = text if text != "" else "Every edge is drawn."
