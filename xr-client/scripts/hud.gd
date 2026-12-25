extends Node3D

## The headset's panel: a 1280×800 canvas on a quad of 1.40×0.875 m. This script is the frame
## (header, six places, rail, the row of fixed actions) and the one door for the scene. What a
## place offers is in the hud_*_pages.gd files, the decision card in hud_decisions.gd, the page
## card in hud_document.gd. The panel holds no state of the graph: a press sends an intent
## (`control_pressed`), and the setters write down what the scene says is so.
##
## Stable node paths under HudViewport/HudControl:
##   Root/Header, Root/TabBar, Root/Tabs (rail and pages, "<PageId>Page"), Root/Actions
##   InterventionPanel, DocumentPanel, DwellReticle (HUD.tscn)

const XRTheme := preload("res://scripts/xr_theme.gd")
const HudIa := preload("res://scripts/hud_ia.gd")
const Widgets := preload("res://scripts/hud_widgets.gd")
const StateButton := preload("res://scripts/hud_state_button.gd")
const Decisions := preload("res://scripts/hud_decisions.gd")
const Document := preload("res://scripts/hud_document.gd")
const ShowPages := preload("res://scripts/hud_show_pages.gd")
const FindPages := preload("res://scripts/hud_find_pages.gd")
const AgentsPages := preload("res://scripts/hud_agents_pages.gd")
const RoomPages := preload("res://scripts/hud_room_pages.gd")
const LayoutPages := preload("res://scripts/hud_layout_pages.gd")
const SettingsPages := preload("res://scripts/hud_settings_pages.gd")
const HudRenderOnDemandScript := preload("res://scripts/hud_render_on_demand.gd")
const HudBatchingScript := preload("res://scripts/hud_batching.gd")

## Render priority of the panel: above the memory route, which draws without a
## depth test (memory_route.rs OVERLAY_RENDER_PRIORITY; a Rust test pins it).
const OVERLAY_RENDER_PRIORITY := 20

# The frame: 24 + 48 + 12 + 64 + 12 + 532 + 12 + 72 + 24 = 800.
const MARGIN: int = 24
const GAP: int = 12
const HEADER_H: int = 48
const TABBAR_H: int = 64
const ACTIONS_H: int = 72
const RAIL_W: int = 244
const DEFAULT_PAGE := "view"

const HINT_META: StringName = &"hint"
## The hint line's letters, smaller for a text its height does not hold (scene credits, a notice).
const HINT_FONTS: Array[int] = [22, 20, 18]
const NOTICE_SEC: float = 8.0
## The figures on Settings › About are read this often, and only while that page is open.
const STATS_MS := 2000
const MIC_BADGE_COLOR: Color = Color(1.0, 0.62, 0.58)  # light enough for 4.5:1 on a lit button
const MIC_BEAT_HINT := "Open for the beat only: this headset listens, and no sound leaves it"
const MIC_VOICE_HINT := "While you hold to talk, your voice goes to the graph's server. Let go to stop"
const MIC_MUTED_HINT := "Nothing in this headset can open the microphone. Press Unmute to be heard"
const MIC_SENDING_HINT := "What you said is still on its way to the graph's server. Press Mute to drop the rest"
const MIC_IDLE_HINT := "The microphone is closed, and nothing is sent. Hold to talk or Hear the beat opens it"

## A second press on a button that acts for everyone counts after CONFIRM_MIN_GAP_MS and before
## CONFIRM_SECONDS (hud_decisions.gd says why).
const CONFIRM_MIN_GAP_MS: int = Decisions.CONFIRM_MIN_GAP_MS
const CONFIRM_SECONDS: float = Decisions.CONFIRM_SECONDS

signal join_requested(room_urn: String)
signal mute_toggled(muted: bool)
## Emitted the instant the wearer approves or denies, before the server has answered.
signal decision_submitted(case_id: String, outcome: String)
## Emitted when the request resolves; `accepted` is the server's verdict.
signal case_decided(case_id: String, outcome: String, accepted: bool)
## A control was pressed. GraphScene owns the effect and all state.
signal control_pressed(action: String)
signal query_execute_pressed()
signal query_clear_pressed()
signal reconnect_pressed()

@onready var hud_control: Control = $HudViewport/HudControl
@onready var intervention_panel: PanelContainer = $HudViewport/HudControl/InterventionPanel
@onready var document_panel: PanelContainer = $HudViewport/HudControl/DocumentPanel
@onready var dwell_reticle: Control = $HudViewport/HudControl/DwellReticle

var widgets := Widgets.new()
var decisions := Decisions.new()
var document := Document.new()
var show_pages := ShowPages.new()
var find_pages := FindPages.new()
var agents_pages := AgentsPages.new()
var room_pages := RoomPages.new()
var layout_pages := LayoutPages.new()
var settings_pages := SettingsPages.new()

## Why no decision may be made just now, or "" (GraphScene).
var decision_blocked: Callable:
	set(v):
		decisions.blocked = v
	get:
		return decisions.blocked

var _ia: Dictionary = {}
var _root: VBoxContainer = null
var _tabs_host: Control = null
var _pages: Dictionary = {}          # page id → Control
var _tab_buttons: Dictionary = {}    # place id → Button
var _rail_buttons: Dictionary = {}   # page id → Button
var _active_page: String = DEFAULT_PAGE
var _last_page: Dictionary = {}      # place id → the page last shown there
var _overflow_warned: Dictionary = {}

var _conn: Label = null
var _remedy: Button = null
var _remedy_place: Control = null
var _room_line: Label = null
var _mic_badge: Label = null
var _edges: Label = null
var _long_text: Label = null
var _long: Panel = null   # a notice too long for the hint line, whole
var _hint: Label = null
var _back: StateButton = null
var _mute: StateButton = null

var _connected: bool = false
var _room_urn: String = ""
var _people: Array = []
var _people_known: bool = false  # the room has said who is in it
var _server_line: String = ""
var _selection_line: String = ""
var _muted: bool = false
var _beat_mic_on: bool = false
var _voice_live: bool = false
var _voice_sending: bool = false
var _link_counts: Vector3i = Vector3i.ZERO
var _avatar_count: int = 0
var _stats_next_ms: int = 0
var _notice_text: String = ""
var _notice_until_ms: int = 0
var _clock_ms: Callable = Time.get_ticks_msec   # a test hands in its own
# ADR-2170: attribution of the scanned scene, on the resting hint line while it is drawn.
var _credits: String = ""
var _overlays: Array[Control] = []
var _covered: bool = false
# The button pressed once that waits for its second press.
var _shared_armed: Button = null
var _shared_armed_text: String = ""
var _shared_armed_ms: int = 0
var _shared_timer: Timer = null


func _ready() -> void:
	# Bind after attachment: nested PackedScene textures have no viewport yet.
	($HudPanel.material_override as StandardMaterial3D).albedo_texture = $HudViewport.get_texture()
	XRTheme.lay_over($HudPanel.material_override as StandardMaterial3D, OVERLAY_RENDER_PRIORITY)
	hud_control.theme = XRTheme.create()
	_shared_timer = Timer.new()
	_shared_timer.one_shot = true
	_shared_timer.timeout.connect(_disarm_shared)
	add_child(_shared_timer)
	widgets.emit = func(action: String) -> void: control_pressed.emit(action)
	widgets.second_press = _second_press
	_build()
	add_child(decisions)
	decisions.setup(self, intervention_panel, $DecideHttp)
	add_child(document)
	document.setup(self, document_panel, $DocHttp)
	# Batch the canvas (boxes as atlas nine-patches under the text), then render
	# the panel only when a control redraws.
	HudBatchingScript.attach($HudViewport)
	HudRenderOnDemandScript.attach($HudViewport)
	show_page(DEFAULT_PAGE)


# --- the frame -------------------------------------------------------------------------

func _build() -> void:
	_ia = HudIa.load_doc()
	if not bool(_ia["ok"]):
		push_warning("HUD: %s — using the built-in seven sections" % _ia["error"])
	var backdrop := Panel.new()
	backdrop.name = "InstrumentSurface"
	backdrop.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	backdrop.mouse_filter = Control.MOUSE_FILTER_IGNORE
	hud_control.add_child(backdrop)
	hud_control.move_child(backdrop, 0)
	for overlay: Control in [intervention_panel, document_panel, dwell_reticle]:
		overlay.z_index = 10
	_root = widgets.page(GAP)
	_root.name = "Root"
	_root.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT, Control.PRESET_MODE_MINSIZE, MARGIN)
	hud_control.add_child(_root)
	_build_header()
	_build_tabs()
	_build_pages()
	_build_actions()
	_build_long_notice()


func _build_header() -> void:
	var header := widgets.row("Header")
	header.custom_minimum_size.y = HEADER_H
	_conn = widgets.label("", "Whether this headset is connected to the graph's server")
	header.add_child(_conn)
	_remedy = widgets.button("Reconnect", _reconnect, "Tries again now. Another server: Settings › Server")
	_remedy.name = "Remedy"
	_remedy.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	# As high as any other button; the line it stands in is lower, so it reaches into the margin.
	_remedy.offset_top = HEADER_H - TABBAR_H
	_remedy_place = Control.new()
	_remedy_place.custom_minimum_size = Vector2(190, HEADER_H)
	_remedy_place.add_child(_remedy)
	header.add_child(_remedy_place)
	_room_line = widgets.line("", "The room you are in and who else is there. More under Room")
	header.add_child(_room_line)
	_edges = widgets.label("", "This headset draws the strongest edges first and leaves the rest out. Show › Labels & size", HINT_FONTS[0])
	_edges.name = "EdgeBadge"
	_edges.add_theme_color_override("font_color", XRTheme.AMBER)
	_edges.visible = false
	header.add_child(_edges)
	# Unmistakable, on every page, while the microphone listens or is muted.
	_mic_badge = widgets.label("", MIC_IDLE_HINT)
	_mic_badge.name = "MicBadge"
	_mic_badge.visible = false
	header.add_child(_mic_badge)
	_root.add_child(header)
	_refresh_connection()


func _build_tabs() -> void:
	var bar := widgets.row("TabBar")
	bar.custom_minimum_size.y = TABBAR_H
	for place: Dictionary in HudIa.PLACES:
		var id: String = place["id"]
		var b := widgets.button(place["label"], show_place.bind(id), place["hint"])
		b.name = "Place_%s" % id
		b.clip_text = true
		XRTheme.add_tab_mark(b)
		bar.add_child(b)
		_tab_buttons[id] = b
	_root.add_child(bar)


func _build_pages() -> void:
	_tabs_host = Control.new()
	_tabs_host.name = "Tabs"
	_tabs_host.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_tabs_host.size_flags_vertical = Control.SIZE_EXPAND_FILL
	# No clip: a clip region splits every canvas batch on both sides of it. The tests hold
	# every page inside the host.
	_root.add_child(_tabs_host)
	var rail := widgets.page()
	rail.name = "Rail"
	rail.anchor_bottom = 1.0
	rail.offset_right = RAIL_W
	_tabs_host.add_child(rail)
	for place: Dictionary in HudIa.PLACES:
		for e: Dictionary in place["pages"]:
			var id: String = e["page"]
			var b := widgets.button(e["label"], show_page.bind(id), "On the desktop: %s" % HudIa.on_desktop(e, _ia["sections"]))
			b.name = "Rail_%s" % id
			b.custom_minimum_size.x = RAIL_W
			b.clip_text = true
			XRTheme.add_tab_mark(b)
			rail.add_child(b)
			_rail_buttons[id] = b
	var built: Dictionary = {}
	for more: Dictionary in [show_pages.build(widgets),
			find_pages.build(widgets, query_execute_pressed.emit, query_clear_pressed.emit),
			agents_pages.build(widgets, open_case, company),
			room_pages.build(widgets, join_requested.emit),
			layout_pages.build(widgets, shared_scope_text()),
			settings_pages.build(widgets, _reconnect)]:
		built.merge(more)
	for id: String in HudIa.page_ids():
		var page: Control = built[id]
		page.name = page_node_name(id)
		page.anchor_right = 1.0
		page.anchor_bottom = 1.0
		if HudIa.place(HudIa.place_of(id))["pages"].size() > 1:
			page.offset_left = RAIL_W + GAP
		page.visible = false
		_tabs_host.add_child(page)
		_pages[id] = page


# The four things wanted at any moment, on every page, and what the control pointed at does.
func _build_actions() -> void:
	var r := widgets.row("Actions")
	r.custom_minimum_size.y = ACTIONS_H
	_hint = widgets.label("", "", HINT_FONTS[0])
	_hint.name = "HintBar"
	_hint.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_hint.size_flags_stretch_ratio = 2.9
	_hint.custom_minimum_size = Vector2(1, ACTIONS_H)
	_hint.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_hint.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_hint.clip_text = true
	r.add_child(_hint)
	_back = widgets.state("Back", "back", "To where you stood before the last jump, Enter or Fit view")
	_back.name = "BackButton"
	r.add_child(_back)
	var fit := widgets.button("Fit view", "fit_view", "Fits the box in focus, and undoes what both hands did to the graph or room")
	fit.name = "FitButton"
	r.add_child(fit)
	_mute = widgets.state("Mute", func() -> void: mute_toggled.emit(not _muted), "")
	_mute.name = "MuteButton"
	r.add_child(_mute)
	var legend := widgets.button("Legend", show_page.bind("legend"), "What the colours and signs mean")
	legend.name = "LegendButton"
	r.add_child(legend)
	_root.add_child(r)
	set_back("", 0)
	set_muted(false)


static func page_node_name(id: String) -> String:
	return id.to_pascal_case() + "Page"


## What the layout pages say of their reach, in the desktop's words (ADR-2189 §2).
func shared_scope_text() -> String:
	return str(_ia["scopes"]["shared"])


# --- which page ------------------------------------------------------------------------

func show_page(id: String) -> void:
	if not _pages.has(id):
		return
	_disarm_shared()
	find_pages.close_keyboards()
	room_pages.close_keyboard()
	_active_page = id
	var place: String = HudIa.place_of(id)
	_last_page[place] = id
	for pid: String in _pages:
		(_pages[pid] as Control).visible = pid == id
	for tid: String in _tab_buttons:
		XRTheme.apply_tab(_tab_buttons[tid], tid == place)
	var on_rail: Array = HudIa.place(place)["pages"]
	for pid: String in _rail_buttons:
		var b: Button = _rail_buttons[pid]
		b.visible = on_rail.size() > 1 and HudIa.place_of(pid) == place
		XRTheme.apply_tab(b, pid == id)
	_stats_next_ms = 0
	if id == "find":
		control_pressed.emit("find_top")
	_check_overflow.call_deferred(id)
	widgets.update_arrows.call_deferred()
	_refresh_agents_tab()


## Opens a place at the page last shown in it.
func show_place(id: String) -> void:
	show_page(str(_last_page.get(id, HudIa.place(id)["pages"][0]["page"])))


func active_page() -> String:
	return _active_page


func active_place() -> String:
	return HudIa.place_of(_active_page)


# Warns once per page when its content is taller than its host, where a control would be out of
# reach. Debug builds only.
func _check_overflow(id: String) -> void:
	if not OS.is_debug_build() or _overflow_warned.has(id):
		return
	var need: float = (_pages[id] as Control).get_combined_minimum_size().y
	var have: float = _tabs_host.size.y
	if have > 1.0 and need > have + 1.0:
		_overflow_warned[id] = true
		push_warning("[HUD overflow] page '%s' needs %.0fpx but its host is %.0fpx" % [id, need, have])


# --- the second press ------------------------------------------------------------------

func _second_press(b: Button, again: String) -> bool:
	if _shared_armed == b:
		if Time.get_ticks_msec() - _shared_armed_ms < CONFIRM_MIN_GAP_MS:
			_shared_armed_ms = Time.get_ticks_msec()
			return false
		_disarm_shared()
		return true
	_disarm_shared()
	_shared_armed = b
	_shared_armed_text = b.text
	_shared_armed_ms = Time.get_ticks_msec()
	b.text = again
	_shared_timer.start(CONFIRM_SECONDS)
	return false


func _disarm_shared() -> void:
	_shared_timer.stop()
	if _shared_armed != null:
		_shared_armed.text = _shared_armed_text
	_shared_armed = null


# --- what lies over the pages ----------------------------------------------------------

# While a card or a screen is up the pages are hidden, so that no ray presses a control behind it.
func _refresh_overlay_shield() -> void:
	var covered: bool = document_panel.visible or _overlays.any(func(o: Control) -> bool: return o.visible)
	if _covered and not covered:
		decisions.settle()  # a decision card under it is now in reach
	_covered = covered
	var up: bool = covered or intervention_panel.visible
	if up:
		_disarm_shared()
	_root.visible = not up


## Puts another full-panel screen over the pages (the connection panel). Whoever shows or
## hides it calls `_refresh_overlay_shield`.
func add_overlay(overlay: Control) -> void:
	_overlays.append(overlay)
	hud_control.add_child(overlay)
	_refresh_overlay_shield()


func show_document(title: String, slug: String) -> void:
	document.open(title, slug)


func hide_document() -> void:
	document.close()


func configure_intervention(http_base: String, nostr_auth: RefCounted) -> void:
	decisions.configure(http_base, nostr_auth)


func show_case(case_id: String, summary: String) -> void:
	decisions.show_case(case_id, summary)


## A case waits, but its card is not to open by itself.
func list_case(case_id: String, summary: String) -> void:
	decisions.cases[case_id] = summary
	cases_changed()


## The case was decided, here or elsewhere: it leaves the card and the list.
func forget_case(case_id: String) -> void:
	decisions.forget_case(case_id)


# Pressed on Agents: brings back the card of a case put off.
func open_case(case_id: String) -> void:
	if decisions.cases.has(case_id):
		decisions.show_case(case_id, str(decisions.cases[case_id]))


# From hud_decisions.gd.
func cases_changed() -> void:
	agents_pages.set_cases(decisions.cases)
	_refresh_agents_tab()
	_refresh_overlay_shield()


func _refresh_agents_tab() -> void:
	var n: int = agents_pages.waiting()
	var b: Button = _tab_buttons["agents"]
	b.text = "Agents" if n == 0 else "Agents ⚠ %d" % n
	b.set_meta(HINT_META, HudIa.place("agents")["hint"] if n == 0 else "%d wait%s for you" % [n, "s" if n == 1 else ""])
	if n > 0:
		b.add_theme_color_override("font_color", XRTheme.AMBER)
	elif active_place() != "agents":
		b.add_theme_color_override("font_color", XRTheme.MUTED)


# --- the hint line ---------------------------------------------------------------------

func _process(_delta: float) -> void:
	if not is_visible_in_tree():
		return
	var notice: String = _notice_text if _notice_active() else ""
	if decisions.is_open():
		decisions.show_notice(notice)
		_show_long("")
		return
	if not _root.visible:
		_show_long("")
		return
	var hint: String = "⚠ " + notice if notice != "" else _resolve_hint()
	if hint == "":
		hint = _credits if _credits != "" else _resting_hint()
	var too_long: bool = notice != "" and not _fits(hint, HINT_FONTS[0])
	if _long.visible != too_long or (too_long and _long_text.text != hint):
		_show_long(hint if too_long else "")
	if too_long:
		hint = "⚠ See above"
	if _hint.text != hint:
		_hint.text = hint
		_hint.add_theme_font_size_override("font_size", _hint_font(hint))
		_hint.add_theme_color_override("font_color", XRTheme.AMBER if notice != "" else XRTheme.MUTED)
	if _active_page == "about" and Time.get_ticks_msec() >= _stats_next_ms:
		_stats_next_ms = Time.get_ticks_msec() + STATS_MS
		_refresh_stats()


func _hint_font(text: String) -> int:
	for px: int in HINT_FONTS:
		if _fits(text, px):
			return px
	return HINT_FONTS[-1]


func _fits(text: String, px: int) -> bool:
	return _hint.get_theme_font("font").get_multiline_string_size(
			text, HORIZONTAL_ALIGNMENT_LEFT, _hint.size.x, px).y <= ACTIONS_H


# Over the lower part of the page, as tall as it needs: a pairing code is of no use cut short.
func _build_long_notice() -> void:
	_long = Panel.new()
	_long.name = "LongNotice"
	_long.z_index = 10
	_long.visible = false
	_long_text = widgets.label("", "", HINT_FONTS[0])
	_long_text.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_long_text.add_theme_color_override("font_color", XRTheme.AMBER)
	_long.add_child(_long_text)
	hud_control.add_child(_long)


func _show_long(text: String) -> void:
	if text == "" and not _long.visible:
		return
	_long.visible = text != ""
	_long_text.text = text
	if text == "":
		return
	var wide: float = hud_control.size.x - 2.0 * MARGIN
	var inner: float = wide - 2.0 * GAP
	var tall: float = _long_text.get_theme_font("font").get_multiline_string_size(
			text, HORIZONTAL_ALIGNMENT_LEFT, inner, HINT_FONTS[0]).y + 2.0 * GAP
	_long_text.position = Vector2(GAP, GAP)
	_long_text.size = Vector2(inner, tall - 2.0 * GAP)
	_long.size = Vector2(wide, tall)
	_long.position = Vector2(MARGIN, hud_control.size.y - MARGIN - ACTIONS_H - GAP - tall)


# What the control under the ray does: the nearest "hint" from it upwards.
func _resolve_hint() -> String:
	var node: Node = $HudViewport.gui_get_hovered_control()
	while node != null:
		if node.has_meta(HINT_META):
			return str(node.get_meta(HINT_META))
		node = node.get_parent()
	return ""


func _resting_hint() -> String:
	return _selection_line if _selection_line != "" else "Point at a control to read what it does"


## Says something on the hint line of every page for `seconds`, in place of the hints.
func flash_notice(text: String, seconds: float = NOTICE_SEC) -> void:
	_notice_text = text
	_notice_until_ms = _clock_ms.call() + int(maxf(seconds, 0.0) * 1000.0)


func _notice_active() -> bool:
	return not _notice_text.is_empty() and _clock_ms.call() < _notice_until_ms


## ADR-2170: the scanned scene's attribution ("" for none).
func set_credits(text: String) -> void:
	_credits = text


func credits_line() -> String:
	return _credits


func _refresh_stats() -> void:
	settings_pages.stats.text = "%d frames a second · %d in headsets here · %s" % [
			int(Engine.get_frames_per_second()), _avatar_count, "connected" if _connected else "not connected"]
	settings_pages.stats.text += "\nLinks between boxes: %d drawn, %d without an end, %d left out" % [
			_link_counts.x, _link_counts.y, _link_counts.z]


# --- header ----------------------------------------------------------------------------

func _reconnect() -> void:
	reconnect_pressed.emit()


func _on_connection_status(connected: bool) -> void:
	_connected = connected
	_refresh_connection()
	room_pages.set_connected(connected)
	_refresh_room_line()


func _refresh_connection() -> void:
	_conn.text = "● Connected" if _connected else "⚠ Not connected"
	_conn.add_theme_color_override("font_color", XRTheme.CYAN if _connected else XRTheme.AMBER)
	_remedy_place.visible = not _connected
	if settings_pages.server_line != null:
		settings_pages.server_line.text = ("Connected" if _connected else "Not connected") \
				+ (". %s" % _server_line if _server_line != "" else ".")


## What is said of the server beside whether it is connected ("" for nothing).
func set_server_line(text: String) -> void:
	_server_line = text
	_refresh_connection()


## The room this headset is in, or is trying to join.
func set_room(urn: String) -> void:
	if urn != _room_urn:
		set_people([], false)  # they were in the other one
	_room_urn = urn
	room_pages.set_room(urn)
	_refresh_room_line()


## Everybody else in the room, as "Ada, at a desk"; not `known` while the room has not said.
func set_people(names: Array, known: bool = true) -> void:
	_people = names
	_people_known = known
	room_pages.set_people(names, known)
	_refresh_room_line()


## Whom a change of the shared graph would surprise, as a button says it before the second
## press; "" with nobody else here. A room that has not said who is in it may hold anybody.
func company() -> String:
	if not _people.is_empty():
		return "for everyone"
	return "" if _people_known or _room_urn == "" else "others may be here"


func _refresh_room_line() -> void:
	if not _connected:
		_room_line.text = RoomPages.room_name(_room_urn)
		return
	if _people.is_empty() and not _people_known:
		_room_line.text = "%s · others not known" % RoomPages.room_name(_room_urn)
		return
	var others: String = "nobody else" if _people.is_empty() else "%d other%s" % [_people.size(), "" if _people.size() == 1 else "s"]
	_room_line.text = "%s · %s" % [RoomPages.room_name(_room_urn), others]


## Who is here, as the Room place says it.
func people_line() -> String:
	return room_pages.people.text


## Edges the graph has that are not drawn (ADR-2188 D2); "" when all are.
func set_edge_readout(text: String) -> void:
	if _edges.text != text:
		_edges.text = text
		show_pages.set_edge_line(text)
	_edges.visible = not text.is_empty()


func edge_readout() -> String:
	return _edges.text if _edges.visible else ""


## Shows Mute as it is, on its button and in the header of every page. Emits nothing.
func set_muted(on: bool) -> void:
	_muted = on
	_refresh_mic()


## Whether the microphone hears for voice just now.
func set_voice_live(live: bool) -> void:
	_voice_live = live
	_refresh_mic()


## Whether speech is still going out after the control was let go.
func set_voice_sending(on: bool) -> void:
	_voice_sending = on
	_refresh_mic()


# The button names what a press does and says beside it what is so.
func _refresh_mic() -> void:
	# What leaves the headset comes before what only listens.
	var state: String = XRTheme.MIC_IDLE
	var hint: String = MIC_IDLE_HINT
	var tint: Color = MIC_BADGE_COLOR
	var badge: String = ""
	if _muted:
		state = XRTheme.MIC_MUTED
		hint = MIC_MUTED_HINT
		tint = XRTheme.AMBER
		badge = state
	elif _voice_live:
		state = XRTheme.MIC_ON
		hint = MIC_VOICE_HINT
		badge = state + ": voice"
	elif _voice_sending:
		state = XRTheme.MIC_SENDING
		hint = MIC_SENDING_HINT
		tint = XRTheme.CYAN
		badge = state + (" · %s: beat" % XRTheme.MIC_ON if _beat_mic_on else "")
	elif _beat_mic_on:
		state = XRTheme.MIC_ON
		hint = MIC_BEAT_HINT
		badge = state + ": beat"
	_mute.text = "Unmute" if _muted else "Mute"
	_mute.show_value(state, badge != "", tint)
	_mute.set_meta(HINT_META, hint)
	_mic_badge.visible = badge != ""
	_mic_badge.text = badge
	_mic_badge.add_theme_color_override("font_color", tint)
	_mic_badge.set_meta(HINT_META, hint)


## Back can undo `steps` things, the last of them being `what`.
func set_back(what: String, steps: int) -> void:
	_back.show_value("←", false)
	_back.disabled = steps == 0
	_back.set_meta(HINT_META, "Undoes the last move: %s" % what if steps > 0 else \
			"Nothing to go back to: you have not jumped, entered a box or fitted the view")


## Drives the ring that fills while a gaze rests on something (SelectionArbiterNode).
func set_dwell_charge(ratio: float) -> void:
	dwell_reticle.set_charge(ratio)


# --- what the scene says is so ---------------------------------------------------------

func set_backend_capabilities(caps: Dictionary) -> void:
	widgets.set_caps(caps)
	decisions.set_caps(caps)


func set_volume_state(focused: StringName, states: Dictionary) -> void:
	show_pages.set_boxes(focused, states)


func set_cross_links(on: bool) -> void:
	show_pages.set_links(on)


func set_link_counts(drawn: int, unresolved: int, overflow: int) -> void:
	_link_counts = Vector3i(drawn, unresolved, overflow)


func set_splat_state(st: Dictionary) -> void:
	show_pages.set_splat(st)


func set_memory_cloud_state(on: bool, status: String, colour_mode: String) -> void:
	show_pages.set_memory(on, status, colour_mode)


func set_memory_route_line(text: String) -> void:
	show_pages.set_route(text)


func set_visual_modes(color_mode: int, hull_source: int, hull_count: int = -1) -> void:
	show_pages.set_visual_modes(color_mode, hull_source, hull_count)


func set_cycles_state(on: bool, pending: bool, count: int) -> void:
	show_pages.set_cycles(on, pending, count)


func set_label_controls(budget: int, text_scale: float) -> void:
	show_pages.set_labels(budget, text_scale)


func set_room_size(words: String) -> void:
	show_pages.set_room_size(words)


func set_type_visible(key: String, on: bool) -> void:
	show_pages.set_type(key, on)


## The node selected, and the box it is in ("" clears it): what the resting hint line says.
func set_selection_info(volume_name: String, label: String) -> void:
	_selection_line = "" if label.is_empty() else "Selected in %s: %s" % [volume_name, label]


func selection_line() -> String:
	return _selection_line


## Another server: what the last one said is not to be read any more.
func forget_server() -> void:
	document.close()
	decisions.forget_all()
	flash_notice("", 0.0)


func set_found_names(status: String, rows: Array) -> void:
	find_pages.set_names(status, rows)


func set_memory_presets(labels: Array) -> void:
	find_pages.set_presets(labels)


func set_memory_scopes(scopes: Array, default_index: int) -> void:
	find_pages.set_scopes(scopes, default_index)


func set_memory_search_status(text: String) -> void:
	find_pages.memory_status.text = text


func set_memory_hits(caption: String, hits: Array) -> void:
	find_pages.set_hits(caption, hits)


func set_query_preview(summary: String, count: int, pending: bool, truncated: bool) -> void:
	find_pages.set_preview(summary, count, pending, truncated)


func hide_query_preview() -> void:
	find_pages.hide_preview()


func set_marked_vars(rows: Array) -> void:
	find_pages.set_vars(rows)


func set_query_edges(concrete: bool) -> void:
	find_pages.set_concrete_edges(concrete)


func set_swarm_roster(rows: Array) -> void:
	agents_pages.set_roster(rows)
	_refresh_agents_tab()


## Said beside the agents, "" for nothing: they may not be those of now.
func set_agents_notice(text: String) -> void:
	agents_pages.set_notice(text)


## Whether the wearer has the list of agents open.
func lists_agents() -> bool:
	return is_visible_in_tree() and _active_page == "agents"


func set_agent_offsets_state(on: bool) -> void:
	agents_pages.glide.show_on(on)


func set_demo_active(active: bool) -> void:
	agents_pages.demo.show_on(active)


func set_avatar_count(count: int) -> void:
	_avatar_count = count


func set_layout_mode_label(text: String) -> void:
	layout_pages.set_mode(text)


func set_control_states(hierarchy_on: bool, is_flat: bool, planes_on: bool, by_mode: bool = false) -> void:
	layout_pages.set_states(hierarchy_on, is_flat, planes_on, by_mode)


## The values behind the steppers, after each press.
func set_control_values(v: Dictionary) -> void:
	layout_pages.set_values(v["spread"], v["shells"], v["gap"], v["physics"], v.get("shells_act", true))
	show_pages.set_sizes(v["node_size"], v["edge_share"])
	settings_pages.details.text = v["details"]


func set_fold_state(level: int) -> void:
	layout_pages.set_fold(level)


func render_forces(group: String, index: int, total: int, enabled: Variant, rows: Array) -> void:
	layout_pages.show_force(group, index, total, enabled, rows)


func set_headset_controls(dwell_ms: int, haptics_on: bool) -> void:
	settings_pages.set_headset(dwell_ms, haptics_on)


func set_passthrough(offered: bool, on: bool) -> void:
	settings_pages.set_passthrough(offered, on)


func set_visual_comfort(reduced_motion: bool, low_cost: bool) -> void:
	if is_node_ready():  # the environment says it once before the panel is built, and again after
		settings_pages.set_comfort(reduced_motion, low_cost)


func set_voice_state(on: bool, ready_to_hear: bool, line: String) -> void:
	settings_pages.set_voice(on, ready_to_hear, line)


func set_spoken_replies(on: bool, why_not: String) -> void:
	settings_pages.set_spoken_replies(on, why_not)


func voice_button_held() -> bool:
	return settings_pages.voice_held()


## `mic_on` is whether the microphone is really open for the beat.
func set_beat_status(line: String, mic_on: bool) -> void:
	settings_pages.set_beat(line, mic_on)
	if mic_on != _beat_mic_on:
		_beat_mic_on = mic_on
		_refresh_mic()


## Help and hints name gestures or buttons, whichever is in use.
func set_bare_hands(on: bool) -> void:
	settings_pages.set_bare_hands(on)


func set_build_info(text: String) -> void:
	settings_pages.build_text.text = text


func build_info() -> String:
	return settings_pages.build_text.text
