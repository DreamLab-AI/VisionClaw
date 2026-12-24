extends Node3D
const BackendCaps := preload("res://scripts/backend_caps.gd")

## In-headset HUD — VR control centre (redesign, task #20).
##
## A tabbed panel rendered into a SubViewport (1280×800) shown on a world-space
## quad (HudPanel, 1.40×0.875 — aspect 1.6, matched to the viewport so the wand
## ray → UV mapping in graph_scene.gd is undistorted). The tab pages, header and
## hover-hint bar are built PROGRAMMATICALLY under HudControl so the layout is one
## source of truth and every control fits its page (no below-the-fold overflow —
## the pre-redesign single-VBox stacked 34 controls past the 640px fold with no
## scroll, hiding the flat-toggle, fold ladder, status and query builder).
##
## The intervention panel, ACSP indicator, dwell reticle and document card remain
## as .tscn OVERLAY nodes (they interrupt any tab). All decision logic/signing
## stays in Rust (NostrAuth); this script wires signals to nodes and issues the
## cold decide POST.
##
## STABLE NODE PATHS (for the flagship rebases — task #18 query builder, #19 fold
## ladder — target these; do not assume the old VBox layout):
##   HudViewport/HudControl/Root/Header            — persistent header row
##   HudViewport/HudControl/Root/TabBar            — the seven ADR-2189 section tabs
##                                                   (from data/ia.json) + Fit, Legend, Explore
##   HudViewport/HudControl/Root/Tabs              — page host (one visible page)
##   HudViewport/HudControl/Root/Tabs/Rail         — the open section's subsections (level 2)
##   HudViewport/HudControl/Root/Tabs/LayersPage   — populations, memory cloud, hulls, splat
##   HudViewport/HudControl/Root/Tabs/QueryPage    — visual query builder
##   (LayoutPage: mode + forces; ShapesPage: hierarchy/view/fold, planes, radial shells, cycles;
##    EncodePage: colour, label budget, text size; LookPage: node/edge size, reduce motion;
##    HeadsetPage: dwell, haptics, low-cost visuals)
##   HudViewport/HudControl/Root/Tabs/PinsPage     — pinned nodes + Unpin All
##   HudViewport/HudControl/Root/Tabs/KeyPage      — colour swatch key (legend)
##   HudViewport/HudControl/Root/Tabs/SessionPage  — room/mute/connection/debug
##   HudViewport/HudControl/Root/Tabs/HelpPage     — controller cheat-sheet
##   HudViewport/HudControl/Root/HintBar           — hover-hint strip (bottom)

# --- Overlay nodes (kept in HUD.tscn — paths unchanged) ----------------------
@onready var hud_control: Control = $HudViewport/HudControl
@onready var acsp_label: Label = $HudViewport/HudControl/AcspIndicator/AcspLabel
@onready var acsp_glow: ColorRect = $HudViewport/HudControl/AcspIndicator/AcspGlow
@onready var intervention_panel: PanelContainer = $HudViewport/HudControl/InterventionPanel
@onready var case_title: Label = $HudViewport/HudControl/InterventionPanel/IVBox/CaseTitle
@onready var case_summary: Label = $HudViewport/HudControl/InterventionPanel/IVBox/CaseSummary
@onready var attribution_notice: Label = $HudViewport/HudControl/InterventionPanel/IVBox/AttributionNotice
@onready var approve_button: Button = $HudViewport/HudControl/InterventionPanel/IVBox/Buttons/ApproveButton
@onready var deny_button: Button = $HudViewport/HudControl/InterventionPanel/IVBox/Buttons/DenyButton
@onready var dwell_reticle: Control = $HudViewport/HudControl/DwellReticle
@onready var decide_http: HTTPRequest = $DecideHttp

# Double-click document view (narrativegoldmine page card) — kept in HUD.tscn.
@onready var document_panel: PanelContainer = $HudViewport/HudControl/DocumentPanel
@onready var doc_title_label: Label = $HudViewport/HudControl/DocumentPanel/DVBox/DHeader/DocTitle
@onready var close_doc_button: Button = $HudViewport/HudControl/DocumentPanel/DVBox/DHeader/CloseDocButton
@onready var doc_scroll: ScrollContainer = $HudViewport/HudControl/DocumentPanel/DVBox/DocScroll
@onready var doc_text: RichTextLabel = $HudViewport/HudControl/DocumentPanel/DVBox/DocScroll/DocText
@onready var scroll_up_button: Button = $HudViewport/HudControl/DocumentPanel/DVBox/DScroll/ScrollUpButton
@onready var scroll_down_button: Button = $HudViewport/HudControl/DocumentPanel/DVBox/DScroll/ScrollDownButton
@onready var doc_http: HTTPRequest = $DocHttp

const HudRenderOnDemandScript := preload("res://scripts/hud_render_on_demand.gd")
const HudBatchingScript := preload("res://scripts/hud_batching.gd")
## FPS readouts refresh at most this often, and only when the value changes:
## each change re-renders the whole HUD canvas.
const FPS_REFRESH_MS := 2000
const NG_PAGE_BASE: String = "https://narrativegoldmine.com/api/pages/"
const DOC_TIMEOUT_SEC: float = 10.0
const DOC_SCROLL_STEP: int = 140
var _doc_title: String = ""
const TAP_HINT_CONTROLLERS := "Tap the beat — or press B/Y, or click the centre of the left trackpad/stick"
# Bare hands, not controllers, are in use (set_bare_hands).
var _bare_hands: bool = false
var _help_text: RichTextLabel = null

# --- Layout constants --------------------------------------------------------
const XRTheme = preload("res://scripts/xr_theme.gd")
const BTN_H: int = 56                       # min wand hit-target height
const MARGIN: int = 24
const HEADER_H: int = 48
const TABBAR_H: int = 56
const HINTBAR_H: int = 44
const HINT_META: StringName = &"hint"
const HINT_DEFAULT: String = "Point at a control for help"
const OnscreenKeyboard := preload("res://scripts/onscreen_keyboard.gd")
# Memory search lists (Query page): heights hold the page inside 532 px. The
# presets region gave up 62 px to the "Type a query" row (ADR-2136).
const MEMORY_PRESETS_H: int = 120
const MEMORY_HITS_H: int = 236
const MEMORY_LIST_FONT: int = 22
const MEMORY_PRESET_CHARS: int = 44
const ACCENT: Color = Color(0.55, 0.80, 1.0)          # active tab / on-state
const IDLE: Color = Color(0.62, 0.66, 0.75)           # inactive tab

# --- Signals (ALL preserved — GraphScene wiring depends on these) ------------
signal join_requested(room_urn: String)
signal mute_toggled(muted: bool)
## Emitted the instant the operator approves/denies — the M2 intervention intent,
## independent of the HTTP round-trip.
signal decision_submitted(case_id: String, outcome: String)
## Emitted when the decide POST resolves; `accepted` is the server verdict.
signal case_decided(case_id: String, outcome: String, accepted: bool)
## Emitted when an operator control-panel button is pressed. GraphScene owns the
## effect (physics POST/PUT, edge/node runtime factors); the HUD only reports the
## intent so all state lives in one place. `action` is one of: reset_layout,
## spread_plus, spread_minus, edges_plus, edges_minus, node_size_plus,
## node_size_minus, hierarchy_toggle, shells_plus, shells_minus, flat_toggle,
## fold_plus, fold_minus, unpin_all.
signal control_pressed(action: String)
## Visual query builder (flagship). GraphScene owns the query state + count fetch;
## the HUD only surfaces the summary/count and re-broadcasts Execute/Clear intent.
signal query_execute_pressed()
signal query_clear_pressed()
## Emitted when the operator asks to reconnect the graph/presence sockets.
signal reconnect_pressed()

const ACSP_GLOW_COLOR: Color = Color(1.0, 0.62, 0.12, 1.0)
# Hard cap on a single decide POST. A stalled request fires request_completed with
# RESULT_TIMEOUT at this point, releasing the single-in-flight decision gate.
const DECIDE_TIMEOUT_SEC: float = 10.0
## Approve and Deny ask for a second press, because a button fires the moment the
## trigger is pulled (ADR-2033) and a slipped ray cannot slide off to cancel. The
## second press counts from CONFIRM_MIN_GAP_MS (sooner is one trigger bouncing)
## until CONFIRM_SECONDS after the first.
## A press sooner than that starts the wait again, so no run of quick presses adds up.
## Longer than a double-click may take (graph_scene.gd DOUBLE_CLICK_SEC).
const CONFIRM_MIN_GAP_MS: int = 600
const CONFIRM_SECONDS: float = 6.0

var _avatar_count: int = 0
var _mtp_ms: float = 0.0
var _connected: bool = false

# M2 intervention state.
var _http_base: String = ""
var _nostr_auth: RefCounted = null  # Rust NostrAuth
var _current_case_id: String = ""
var _last_outcome: String = ""
# Case id captured at POST time. show_case() can swap _current_case_id between the
# request and its response; the completion handler must attribute the verdict to
# the case that was actually submitted, not whatever is on screen now.
var _pending_case_id: String = ""
# NIP-46 (owner ruling 2026-12-20): the human's own reasoning for the next
# decision, and the server's id for a decision awaiting the human's signer.
var _decision_reasoning: String = ""
var _signer_request_id: String = ""
# The outcome whose button was pressed once and waits for its second press.
var _confirm_outcome: String = ""
var _confirm_armed_ms: int = 0
var _confirm_timer: Timer = null
# The card can open under a ray that is busy with something else: a key, a button, a double-click.
const CARD_SETTLE_MS: int = 800
var _card_shown_ms: int = 0
var _card_covered: bool = false
## Why no decision may be made just now, or "". GraphScene knows what the wearer can see.
var decision_blocked: Callable = Callable()
# Likewise for the buttons that change the graph for everyone and cannot be undone.
var _shared_armed: Button = null
var _shared_armed_text: String = ""
var _shared_armed_ms: int = 0
var _shared_timer: Timer = null
var _open_case_count: int = 0
var _pulse_time: float = 0.0

# --- Built-UI node references (assigned in _build_ui) -------------------------
var _root: VBoxContainer = null
var _tabs_host: Control = null
var _hint_bar: Label = null
var _conn_dot: Label = null
var _room_header: Label = null
var _fps_header: Label = null
var _fps_shown: int = -1
var _fps_next_ms: int = 0
var _pages: Dictionary = {}          # tab id → page Control
var _tab_buttons: Dictionary = {}    # section id → Button (ADR-2189 section tabs)
var _active_tab: String = "layers"   # the visible page id
var _active_section: String = "layers"
var _section_page: Dictionary = {}   # section id → last page shown in it
var _rail: VBoxContainer = null
var _rail_buttons: Array = []        # pooled level-2 buttons (RAIL_MAX)
var _ia: Dictionary = {}             # HudIa.load_doc() result
var _label_ctl: Label = null         # Encode › Labels readouts
var _text_ctl: Label = null
var _dwell_ctl: Label = null         # System › Headset readouts
var _haptics_button: Button = null
var _motion_toggle: CheckButton
var _quality_toggle: CheckButton
var _overflow_warned: Dictionary = {}
var _scroll_regions: Array = []      # scroll-region wrapper HBoxes (▲▼ visibility)

# Graph-page controls needing live state / status.
var _controls_status: Label = null
var _hierarchy_button: Button = null
var _flat_toggle_button: Button = null
var _planes_toggle_button: Button = null
var _layout_mode_button: Button = null
var _cycles_button: Button = null
# Query page modes and memory search (memory_search.gd).
var _query_mode: String = "graph"
var _query_mode_graph_button: Button = null
var _query_mode_memory_button: Button = null
var _query_graph_box: VBoxContainer = null
var _query_memory_box: VBoxContainer = null
var _memory_search_status: Label = null
var _memory_preset_grid: GridContainer = null
var _memory_hit_list: VBoxContainer = null
var _memory_preset_buttons: Array = []
var _memory_hit_buttons: Array = []
# On-screen keyboard for typed memory queries (ADR-2136): replaces the memory
# lists on the Query page while open.
var _memory_type_button: Button = null
var _memory_keyboard_box: VBoxContainer = null
var _memory_keyboard_entry: Label = null
var _keyboard_buttons: Dictionary = {}   # key id → Button
var _keyboard := OnscreenKeyboard.new()
# The same keyboard model, typing the decision reasoning inside the intervention
# panel (the Query page is hidden by the overlay shield while a case is up).
var _reasoning_keyboard := OnscreenKeyboard.new()
var _reasoning_keyboard_box: VBoxContainer = null
var _reasoning_keyboard_entry: Label = null
var _reasoning_label: Label = null
var _reasoning_type_button: Button = null
var _reasoning_typing: bool = false
var _panel_anchor_top: float = 0.6   # the panel's resting top, restored when typing ends
var _memory_typing: bool = false
# Where a typed query searches: "" = all of memory, else one namespace.
# memory_search.gd supplies the list (set_memory_scopes); the Scope key cycles.
var _memory_scopes: Array = [""]
var _memory_scope_index: int = 0
## True between the slider's drag_started and drag_ended: read-back waits.
var _color_mode_button: Button = null   # WP1 domain/community toggle (Graph page)
var _hulls_button: Button = null        # WP4 hull source cycle (Graph page)
# Wave 2, Feature 3 — type show/hide toggles (Graph tab). Each tracks its own
# visible bool so the label/tint reflects state; the class code is in the action.
var _type_knowledge_button: Button = null
var _type_ontology_button: Button = null
var _type_agent_button: Button = null
var _type_visible: Dictionary = {"knowledge": true, "ontology": true, "agent": true}
# Memory cloud (XR WP6): on/off + colour-mode cycle. GraphScene owns the state
# and pushes labels back through set_memory_cloud_state.
var _memory_cloud_button: Button = null
var _memory_colour_button: Button = null
# One line under the Layers grid: the shown route's sidecar agreement, worded
# as the desktop panel (describeAgreement); hidden without a route.
var _memory_route_label: Label = null
## Render priority of the panel: above the memory route, which draws without a
## depth test (memory_route.rs OVERLAY_RENDER_PRIORITY; a Rust test pins it).
const OVERLAY_RENDER_PRIORITY := 20
## Font size of that line (the theme's 28 would push the Graph page past 532 px).
const MEMORY_ROUTE_FONT := 20
var _fold_plus_button: Button = null
var _fold_minus_button: Button = null
var _demo_button: Button = null
var _agent_offsets_button: Button = null
# Query page.
var _query_summary_label: Label = null
var _query_count_label: Label = null
var _query_vars_list: VBoxContainer = null
# Pins page.
var _pins_count_label: Label = null
var _unpin_all_button: Button = null
var _pins_list: VBoxContainer = null
var _swarm_list: VBoxContainer = null
var _swarm_count_label: Label = null
# Session page.
var _room_label: Label = null
var _room_entry: LineEdit = null
var _mute_toggle: CheckButton = null
var _muted: bool = false
var _debug_stats: Label = null
var _people_label: Label = null
var _conn_status_label: Label = null
# What is deployed (BuildStamp.line): commit, export and library times, backend.
var _build_label: Label = null
var _build_text: String = ""
# Volume row (ADR-2159): one show/hide button per volume and a focus button.
# The focused volume's connection decides which global controls are live.
const VOLUME_IDS: Array[StringName] = [&"knowledge", &"ontology", &"codescape"]
var _volume_buttons: Dictionary = {}     # volume_id → Button
var _focus_button: Button = null
var _front_button: Button = null
# The selected node, as one line ("" = nothing selected), appended to the
# connection status line by set_selection_info.
var _selection_line: String = ""
var _focused_volume: StringName = &"knowledge"
var _enter_button: Button = null        # Enter / Leave the focused volume's space (ADR-2166)
var _volume_states: Dictionary = {}
# Cross-volume link layer (ADR-2164): toggle face and the debug-strip counts.
var _links_button: Button = null
var _links_on: bool = false
var _link_counts: Vector3i = Vector3i.ZERO   # drawn, unresolved, overflow
const VOLUME_SHORT := {&"knowledge": "KG", &"ontology": "Onto", &"codescape": "Code"}
# ADR-2143 A6: what the active backend serves, and every control that may be
# greyed by it (action → [Button]); filled by _action_btn as pages are built.
var _caps: Dictionary = {}
var _action_buttons: Dictionary = {}
var _query_exec_button: Button = null
const HINT_BASE_META: StringName = &"hint_base"
var _backend_line: String = ""
# Beat row (Session page) + header mic badge (WP5/WP8).
const MIC_BADGE_COLOR: Color = Color(1.0, 0.32, 0.30)
const MIC_HINT := "The microphone is on. For the beat, the sound is analysed here and never sent; for voice, it goes to your server while you hold the control. Neither is kept"
var _beat_label: Label = null
var _beat_tap_button: Button = null
var _beat_mic_button: Button = null
var _bursts_button: Button = null
var _mic_badge: Label = null
var _beat_badge: String = "● MIC"
var _voice_toggle: Button = null
var _voice_hold: Button = null
var _voice_line: Label = null
var _voice_on: bool = false
var _voice_live: bool = false
# ADR-2188 D2 / ADR-2179 P4: "Edges N of M drawn" whenever a volume draws fewer
# edges than its topology has. Hidden when nothing is dropped.
const EDGE_BADGE_COLOR: Color = Color(1.0, 0.75, 0.3)
var _edge_badge: Label = null
var _beat_mic_on: bool = false
var _bursts_on: bool = true

# ADR-2189: the tab bar is the seven sections of data/ia.json (HudIa); each section
# holds one or more pages, chosen on the rail. TAB_ORDER is the page build order and
# TAB_LABELS names each page node ("%sPage"), so `_show_tab(<page id>)` and the
# Tabs/<Name>Page paths stay stable.
const HudIa := preload("res://scripts/hud_ia.gd")
const TAB_ORDER: Array[String] = ["layers", "query", "pins", "encode", "key", "layout", "shapes", "forces", "look", "swarm", "session", "headset", "help"]
const TAB_LABELS: Dictionary = {
	"layers": "Layers", "query": "Query", "pins": "Pins", "encode": "Encode", "key": "Key", "layout": "Layout",
	"shapes": "Shapes", "forces": "Forces", "look": "Look", "swarm": "Swarm", "session": "Session",
	"headset": "Headset", "help": "Help",
}
const DEFAULT_PAGE := "layers"
## Level-2 rail: width taken from the page host, and the most entries a section has.
## Wide enough for its longest label in the theme's font.
const RAIL_W: int = 244
const RAIL_GAP: int = 12
const RAIL_MAX: int = 3
## Wrap width of the Look page's status text (the page is about 1010 px wide).
const STATUS_WRAP_W: int = 900

# Agent status → roster dot colour (ADR-140, Pillar 3). Mirrors
# render_store::agent_status_color: idle slate / working green / blocked amber-red /
# done cyan-white. No word = a greyer slate.
const SWARM_STATUS_COLORS: Dictionary = {
	0: Color(0.50, 0.58, 0.68),
	1: Color(0.30, 0.90, 0.72),
	2: Color(1.0, 0.35, 0.20),
	3: Color(0.60, 0.85, 1.0),
	4: Color(0.62, 0.60, 0.72),
}

# --- Colour key (Key tab) ----------------------------------------------------
# Every swatch mirrors the constant that actually paints the scene, so the key
# is a legend of the live palette rather than a decorative one. Keep each entry
# in lockstep with its cited source; agent status rows reuse SWARM_STATUS_COLORS.
const GOLDEN_RATIO_CONJ: float = 0.61803398875               # render_store::community_color / query_var_color hue walk
const KEY_ANOMALY: Color = Color(1.0, 0.15, 0.1)             # render_store::community_color warn blend
const KEY_EDGE_FLOW: Color = Color(1.0, 0.80, 0.36)          # materials/edge_flow.gdshader flow_color
const KEY_EDGE_SUBCLASS: Color = Color(0.62, 0.50, 1.0)      # materials/edge_flow.gdshader subclass_color
const KEY_EDGE_INFERRED: Color = Color(1.0, 0.66, 0.12)      # materials/edge_flow.gdshader inferred_color
const KEY_RAY_IDLE: Color = Color(0.35, 0.7, 1.0)            # graph_scene.gd RAY_IDLE_COLOR
const KEY_RAY_ACTIVE: Color = Color(0.3, 1.0, 0.4)           # graph_scene.gd RAY_ACTIVE_COLOR
const KEY_PANEL_HOVER: Color = Color(0.4, 0.9, 0.94)         # spatial_environment.gd HOVER_COLOR
const KEY_PANEL_GRAB: Color = Color(1.0, 0.72, 0.32)         # spatial_environment.gd GRAB_COLOR
const KEY_AVATAR_IDLE: Color = Color(0.42, 0.6, 0.9)         # agent_avatar.gd COLOR_IDLE
const KEY_BADGE: Color = Color(0.9, 0.95, 1.0)              # agent_avatar.gd COLOR_WORK_BADGE
const KEY_AVATAR_AWAITING: Color = Color(1.0, 0.62, 0.12)    # agent_avatar.gd COLOR_AWAITING
const KEY_AVATAR_SPEAKING: Color = Color(0.7, 0.85, 1.0)     # agent_avatar.gd COLOR_SPEAKING
# Role accents mirror agent_role.gd ROLES (silhouette + 2-letter badge also differ).
const KEY_ROLE_COLORS: Array[Color] = [
	Color("#56CFE1"), Color("#F6BD60"), Color("#7B9EFF"), Color("#D98ACD"), Color("#8FD175"), Color("#F08A62"),
]
# WP1 domain swatches: a deliberate copy of render_store's palette
# (xr-client/rust/src/domain_palette.rs ← client/.../domainColors.ts). The Rust
# test tests/domain_palette_parity.rs parses these two tables and fails on drift.
# Rows: [domain key, short label, colour].
const KEY_DOMAIN_SWATCHES: Array = [
	["artificial-intelligence", "AI", Color("#4FC3F7")],
	["blockchain", "Blockchain", Color("#81C784")],
	["robotics", "Robotics", Color("#FFB74D")],
	["spatial-computing", "Spatial", Color("#CE93D8")],
	["distributed-collaboration", "Collab", Color("#4DB6AC")],
	["infrastructure", "Infra", Color("#FFD54F")],
	["space-science-and-systems", "Space", Color("#646b9f")],
	["earth-observation-and-geospatial-sensing", "Earth obs", Color("#438273")],
	["supply-chains-and-logistics", "Supply", Color("#C0793A")],
]
const KEY_DOMAIN_FALLBACK: Color = Color("#90A4AE")
## Mirrors NO_COMMUNITY_RGB in rust/src/render_store.rs.
const KEY_NO_COMMUNITY := Color(0.55, 0.58, 0.62)
# WP4 hull swatches: the first four of hulls.rs GPU_CLUSTER_COLORS (parity-tested).
const KEY_HULL_SWATCHES: Array = [Color("#4FC3F7"), Color("#81C784"), Color("#FFB74D"), Color("#CE93D8")]
# Work-beam action colours: semantic.rs AGENT_ACTION_COLORS = materials/agent_beam.gdshader
# action_*_color = desktop frameTypes.ts AGENT_ACTION_COLORS (Query..Transform).
const KEY_BEAM_ACTIONS: Array[Color] = [
	Color("#3b82f6"), Color("#eab308"), Color("#22c55e"), Color("#ef4444"), Color("#a855f7"), Color("#06b6d4"),
]
# memory_flash burst verbs: semantic.rs MEMORY_ACTION_PROFILES = desktop semanticEncoding.ts.
const KEY_BURST_STORE: Color = Color("#39ff14")
const KEY_BURST_RETRIEVE: Color = Color("#4fc3f7")
const KEY_BURST_SEARCH: Color = Color("#00fff7")
const KEY_BURST_LIST: Color = Color("#ffd54f")
const KEY_BURST_DELETE: Color = Color("#ff4444")
const KEY_BURST_ACCESS: Color = Color("#9ad6ff")
const KEY_META: StringName = &"key"                          # set on every key row (label text) — tests count these
const SWATCH_PX: int = 34
const KEY_REGION_H: int = 452                                # header + region must fit the 532px page host

# --- Transient operator notice (bottom strip) --------------------------------
# A rejected server write used to vanish into push_warning where no one in the
# headset could see it. flash_notice() overrides the hover hint on EVERY tab for
# a few seconds so the failure (and its remedy) is readable in-HMD.
const NOTICE_SEC: float = 8.0
const NOTICE_COLOR: Color = Color(1.0, 0.72, 0.32)
var _notice_text: String = ""
## ADR-2170: the Gaussian splat credits (attribution, licence link, "modified (decimated)"),
## shown on the resting hint line while a splat scene is drawn. Hover hints and notices win.
var _credits_line: String = ""
const CREDITS_FONT: int = 18
var _credits_font_on: bool = false
var _splat_row: HBoxContainer = null
var _splat_header: Label = null
var _splat_button: Button = null
var _splat_entered: bool = false
var _splat_toggle: Button = null       # Session volume row: splat scene on/off (ADR-2170)
var _merge_row: HBoxContainer = null   # Layout page: merged splat space and its scale (ADR-2178)
var _merge_button: Button = null
var _scale_down: Button = null
var _scale_up: Button = null
var _notice_until_ms: int = 0
var _hint_bar_notice_mode: bool = false
var _overlays: Array[Control] = []
var _server_line: String = ""
var _room_toggle: CheckButton = null


func _ready() -> void:
	# Bind after attachment: nested PackedScene textures have no viewport yet.
	($HudPanel.material_override as StandardMaterial3D).albedo_texture = $HudViewport.get_texture()
	XRTheme.lay_over($HudPanel.material_override as StandardMaterial3D, OVERLAY_RENDER_PRIORITY)
	_build_ui()
	# Batch the canvas (boxes as atlas nine-patches under the text), then render
	# the panel only when a control redraws (perf: was every frame, 59+ calls).
	HudBatchingScript.attach($HudViewport)
	HudRenderOnDemandScript.attach($HudViewport)
	# Overlay wiring (nodes from HUD.tscn).
	approve_button.pressed.connect(_on_approve_pressed)
	deny_button.pressed.connect(_on_deny_pressed)
	_confirm_timer = Timer.new()
	_confirm_timer.one_shot = true
	_confirm_timer.timeout.connect(_disarm_confirmation)
	add_child(_confirm_timer)
	_shared_timer = Timer.new()
	_shared_timer.one_shot = true
	_shared_timer.timeout.connect(_disarm_shared)
	add_child(_shared_timer)
	if decide_http != null:
		decide_http.request_completed.connect(_on_decide_completed)
		# Bound every decide POST: without a finite timeout a stalled connection
		# never fires request_completed, so _pending_case_id would block the
		# decision gate forever.
		decide_http.timeout = DECIDE_TIMEOUT_SEC
	# Pairing code requests (finding 4, 2026-12-21): created here so the scene
	# file needs no new node.
	_pair_code_http = HTTPRequest.new()
	_pair_code_http.timeout = DECIDE_TIMEOUT_SEC
	add_child(_pair_code_http)
	_pair_code_http.request_completed.connect(_on_pairing_code_completed)
	close_doc_button.pressed.connect(hide_document)
	scroll_up_button.pressed.connect(func() -> void: doc_scroll.scroll_vertical -= DOC_SCROLL_STEP)
	scroll_down_button.pressed.connect(func() -> void: doc_scroll.scroll_vertical += DOC_SCROLL_STEP)
	# Hints on the overlay controls too (their hover-hints resolve the same way).
	approve_button.set_meta(HINT_META, "Approve this case (press twice)")
	deny_button.set_meta(HINT_META, "Deny this case (press twice)")
	close_doc_button.set_meta(HINT_META, "Close the page card")
	scroll_up_button.set_meta(HINT_META, "Scroll the page up")
	scroll_down_button.set_meta(HINT_META, "Scroll the page down")
	if doc_http != null:
		doc_http.request_completed.connect(_on_doc_completed)
		doc_http.timeout = DOC_TIMEOUT_SEC
	_show_tab(DEFAULT_PAGE)
	set_process(true)


# --- UI construction ---------------------------------------------------------

func _build_ui() -> void:
	# One base font size for the whole panel so text is legible on the 1.4m quad in
	# VR (default theme font is tuned for desktop and reads tiny at headset scale).
	hud_control.theme = XRTheme.create()
	var backdrop := Panel.new()
	backdrop.name = "InstrumentSurface"
	backdrop.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	backdrop.mouse_filter = Control.MOUSE_FILTER_IGNORE
	hud_control.add_child(backdrop)
	hud_control.move_child(backdrop, 0)
	# Overlays remain above all programmatically constructed pages.
	for overlay in [intervention_panel, document_panel, dwell_reticle]:
		overlay.z_index = 10
	$HudViewport/HudControl/AcspIndicator.z_index = 2
	approve_button.add_theme_stylebox_override("normal", XRTheme.box(Color("163b36"), Color("6ce0bb")))
	deny_button.add_theme_stylebox_override("normal", XRTheme.box(Color("402635"), Color("ef99a9")))
	_build_reasoning_ui()

	_root = VBoxContainer.new()
	_root.name = "Root"
	# _root is a child of the (non-container) HudControl, so anchors apply: fill it
	# minus a uniform margin.
	_root.anchor_right = 1.0
	_root.anchor_bottom = 1.0
	_root.offset_left = MARGIN
	_root.offset_top = MARGIN
	_root.offset_right = -MARGIN
	_root.offset_bottom = -MARGIN
	_root.add_theme_constant_override("separation", 10)
	hud_control.add_child(_root)

	_build_header()
	_build_tab_bar()
	_build_pages_host()
	_build_hint_bar()


func _build_header() -> void:
	var header := HBoxContainer.new()
	header.name = "Header"
	header.custom_minimum_size = Vector2(0, HEADER_H)
	header.add_theme_constant_override("separation", 16)
	_conn_dot = _mk_label("● OFF", "Graph socket connection status")
	_conn_dot.add_theme_color_override("font_color", Color(0.9, 0.35, 0.3))
	_room_header = _mk_label("Room: -", "Current collaboration room")
	var spacer := Control.new()
	spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_fps_header = _mk_label("FPS --", "Render framerate")
	header.add_child(_conn_dot)
	# WP8: unmistakable while the microphone is listening (beat sync, opt-in).
	_mic_badge = _mk_label("● MIC", MIC_HINT)
	_mic_badge.name = "MicBadge"
	_mic_badge.add_theme_color_override("font_color", MIC_BADGE_COLOR)
	_mic_badge.visible = false
	header.add_child(_mic_badge)
	_edge_badge = _mk_label("", "Edges the graph has that are not drawn (triangle budget or an end not drawn); the heaviest are drawn first")
	_edge_badge.name = "EdgeBadge"
	_edge_badge.add_theme_color_override("font_color", EDGE_BADGE_COLOR)
	_edge_badge.visible = false
	header.add_child(_edge_badge)
	header.add_child(_room_header)
	header.add_child(spacer)
	header.add_child(_fps_header)
	# Reserve the overlay badge footprint; FPS and long room names must not
	# render underneath the persistent ACSP indicator.
	_room_header.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_room_header.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var badge_space := Control.new()
	badge_space.custom_minimum_size = Vector2(272, 0)
	header.add_child(badge_space)
	_root.add_child(header)
	_root.add_child(_hsep())


# ── ADR-2033: every ray-driven control fires on PRESS ───────────────────────
#
# Pulling the Vive trigger jolts the pointer ray 20-30px. In Godot's default
# release action mode the button waits for the release, which by then often lands
# outside the control — so the press is silently cancelled and the user sees a
# dead button (observed live 2026-08-31). Firing on press removes the jolt from
# the dispatch path entirely.
#
# The rule is "every ray-driven control", so it must not be applied by hand at
# each construction site: the closeout found eleven Button/CheckButton sites in
# this file and only three assignments, leaving Query Execute/Clear, swarm
# teleport, Join Room, Mute, Reconnect and both scroll arrows on release mode.
# XRTheme.press_fire is the single place the mode is set; route every new control
# through it rather than assigning action_mode again. The buttons HUD.tscn
# declares carry `action_mode = 0` in the scene.
#
# Returns the button so it can wrap a constructor inline:
#     var b := _press_fire(Button.new())
func _press_fire(b: BaseButton) -> BaseButton:
	return XRTheme.press_fire(b)


func _build_tab_bar() -> void:
	# ADR-2189 §1: the seven sections, labels and order from data/ia.json (the
	# desktop's own generated vocabulary), then Fit, Legend and Explore (§3). Ten
	# buttons, as many as the ten tabs this bar had before.
	_ia = HudIa.load_doc()
	if not bool(_ia["ok"]):
		push_warning("HUD: %s — using the built-in seven sections" % _ia["error"])
	var bar := HBoxContainer.new()
	bar.name = "TabBar"
	bar.custom_minimum_size = Vector2(0, TABBAR_H)
	bar.add_theme_constant_override("separation", 8)
	for sec: Dictionary in _ia["sections"]:
		var sid: String = sec["id"]
		var b := _press_fire(Button.new()) as Button
		b.name = "Section_%s" % sid
		b.text = "Agents" if sid == "agents" else str(sec["label"])
		b.custom_minimum_size = Vector2(0, TABBAR_H)
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		b.set_meta(HINT_META, "%s (section %s, as on the desktop)" % [sec["label"], sec["hotkey"]])
		b.pressed.connect(_show_section.bind(sid))
		bar.add_child(b)
		_tab_buttons[sid] = b
	for spec: Array in [["Fit", "fit_view", "Fit the focused volume back into its box"],
			["Legend", "", "Show the colour key (Encode › Legend)"],
			["Explore", "", "Open Explore: the query builder and memory search"]]:
		var b := _press_fire(Button.new()) as Button
		b.name = "%sButton" % spec[0]
		b.text = spec[0]
		b.custom_minimum_size = Vector2(0, TABBAR_H)
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		b.set_meta(HINT_META, spec[2])
		b.add_theme_color_override("font_color", ACCENT)
		match spec[0]:
			"Fit":
				b.pressed.connect(func() -> void: emit_signal("control_pressed", "fit_view"))
			"Legend":
				b.pressed.connect(_show_tab.bind("key"))
			_:
				b.pressed.connect(_show_tab.bind("query"))
		bar.add_child(b)
	_root.add_child(bar)


## The scope text for a subsection of physics controls (ADR-2189 §2), from ia.json.
func shared_scope_text() -> String:
	return str((_ia.get("scopes", HudIa.FALLBACK_SCOPES) as Dictionary).get("shared", HudIa.FALLBACK_SCOPES["shared"]))


## Section ids on the tab bar, in order (tests, parity with ia.json).
func section_ids() -> Array[String]:
	var out: Array[String] = []
	for sid: String in _tab_buttons:
		out.append(sid)
	return out


func _scope_label() -> Label:
	var l := _mk_label("Shared: " + shared_scope_text(), "These controls write the server's one physics document, so every viewer's layout changes")
	l.name = "SharedScope"
	l.add_theme_color_override("font_color", NOTICE_COLOR)
	l.add_theme_font_size_override("font_size", 20)
	return l


func _build_pages_host() -> void:
	_tabs_host = Control.new()
	_tabs_host.name = "Tabs"
	_tabs_host.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_tabs_host.size_flags_vertical = Control.SIZE_EXPAND_FILL
	# No clip: a clip region splits every canvas batch on both sides of it (4 draw
	# calls per HUD render, measured). Pages are held inside the 532 px host by
	# the GUT fit tests, so the clip only guarded against a layout bug.
	_tabs_host.clip_contents = false
	_root.add_child(_tabs_host)

	# Level 2 (ADR-2189 §1): the open section's subsections on a rail at the left of
	# the page host. A rail costs width, not height, so every page keeps the 532 px.
	_rail = VBoxContainer.new()
	_rail.name = "Rail"
	_rail.anchor_bottom = 1.0
	_rail.offset_right = RAIL_W
	_rail.add_theme_constant_override("separation", 8)
	for i: int in range(RAIL_MAX):
		var rb := _press_fire(Button.new()) as Button
		rb.name = "RailButton%d" % i
		rb.custom_minimum_size = Vector2(RAIL_W, BTN_H)
		# A longer label is cut rather than pushing the rail over the page.
		rb.clip_text = true
		rb.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		rb.set_meta(HINT_META, "Show this part of the section")
		rb.visible = false
		rb.pressed.connect(_on_rail_pressed.bind(i))
		_rail.add_child(rb)
		_rail_buttons.append(rb)
	_tabs_host.add_child(_rail)

	_pages["layers"] = _build_layers_page()
	_pages["layout"] = _build_layout_page()
	_pages["forces"] = _build_forces_page()
	_pages["shapes"] = _build_shapes_page()
	_pages["query"] = _build_query_page()
	_pages["pins"] = _build_pins_page()
	_pages["swarm"] = _build_swarm_page()
	_pages["key"] = _build_key_page()
	_pages["encode"] = _build_encode_page()
	_pages["look"] = _build_look_page()
	_pages["session"] = _build_session_page()
	_pages["headset"] = _build_headset_page()
	_pages["help"] = _build_help_page()
	for id: String in TAB_ORDER:
		var page: Control = _pages[id]
		page.name = "%sPage" % TAB_LABELS[id]
		# Pages fill the (non-container) Tabs host via anchors, right of the rail.
		page.anchor_right = 1.0
		page.anchor_bottom = 1.0
		page.offset_left = RAIL_W + RAIL_GAP
		page.visible = false
		_tabs_host.add_child(page)


func _build_hint_bar() -> void:
	_root.add_child(_hsep())
	_hint_bar = Label.new()
	_hint_bar.name = "HintBar"
	_hint_bar.custom_minimum_size = Vector2(0, HINTBAR_H)
	_hint_bar.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_hint_bar.text = "ⓘ " + HINT_DEFAULT
	_hint_bar.add_theme_color_override("font_color", ACCENT)
	_root.add_child(_hint_bar)


# --- Pages -------------------------------------------------------------------

# ADR-2189 Layers: what is in the scene. The type toggles are population scoping
# (they remove, ADR-2189 §5); the memory cloud, hulls and the splat scene follow.
func _build_layers_page() -> VBoxContainer:
	var page := VBoxContainer.new()
	page.add_theme_constant_override("separation", 6)
	# Wave 2, Feature 3 — type show/hide filter. One wand-clickable toggle per node
	# class; pressing flips visibility and emits control_pressed
	# "type_toggle:<class>:<0|1>" (1 = now visible). graph_scene forwards to the
	# render store's set_type_visible.
	page.add_child(_group_header("Populations"))
	var g3 := _grid(3)
	_type_knowledge_button = _type_toggle_btn("Knowledge", "knowledge")
	_type_ontology_button = _type_toggle_btn("Ontology", "ontology")
	_type_agent_button = _type_toggle_btn("Agents", "agent")
	g3.add_child(_type_knowledge_button)
	g3.add_child(_type_ontology_button)
	g3.add_child(_type_agent_button)
	page.add_child(g3)
	page.add_child(_group_header("Memory cloud"))
	var gm := _grid(3)
	_memory_cloud_button = _action_btn("Memory: Off", "memory_cloud_toggle", "Show / hide the live memory cloud (RuVector sample); point at a dot for its key")
	_memory_cloud_button.add_theme_color_override("font_color", IDLE)
	_memory_colour_button = _action_btn("Cloud: Namespace", "memory_cloud_colour", "Colour the memory cloud by namespace, source type or age")
	gm.add_child(_memory_cloud_button)
	gm.add_child(_memory_colour_button)
	# Cluster hulls (Layers › Cluster hulls) take the memory row's free cell, so the
	# page holds its groups inside 532 px (Invariant 5).
	_hulls_button = _action_btn("Hulls: Off", "hulls_cycle", "Cluster hulls: translucent hulls around server clusters, off / clusters / communities")
	gm.add_child(_hulls_button)
	# The grid and the route line share one tight box so the line costs one
	# 20 px-font row.
	var memory_row := VBoxContainer.new()
	memory_row.name = "MemoryRow"
	memory_row.add_theme_constant_override("separation", 2)
	memory_row.add_child(gm)
	_memory_route_label = _mk_label("", "Sidecar hits outside the sample have no point in the cloud, so only sampled hits are compared with the desktop's local route")
	_memory_route_label.name = "MemoryRouteStats"
	_memory_route_label.add_theme_font_size_override("font_size", MEMORY_ROUTE_FONT)
	_memory_route_label.autowrap_mode = TextServer.AUTOWRAP_OFF
	_memory_route_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_memory_route_label.clip_text = true
	_memory_route_label.visible = false
	memory_row.add_child(_memory_route_label)
	page.add_child(memory_row)
	# ADR-2170: the splat scene is not a graph volume (no focus, no server). Its on/off
	# switch sits in Layers › Splat scene with Enter (ADR-2189; it was in the Session row).
	var splat_toggle_row := HBoxContainer.new()
	splat_toggle_row.name = "SplatToggleRow"
	_splat_toggle = _press_fire(Button.new()) as Button
	_splat_toggle.name = "SplatToggle"
	_splat_toggle.custom_minimum_size = Vector2(0, BTN_H)
	_splat_toggle.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_splat_toggle.set_meta(HINT_META, "Turn the Gaussian splat scene on or off (remembered). Enter it below once it has loaded")
	_splat_toggle.pressed.connect(func() -> void: emit_signal("control_pressed", "splat_toggle"))
	splat_toggle_row.add_child(_splat_toggle)
	page.add_child(splat_toggle_row)
	_build_splat_group(page)
	return page


# ADR-2189 Encode: what colour and labels mean. Colour mode; the ADR-2188 D5 label
# budget and the node-label text size (audit finding 13), both headset-local.
func _build_encode_page() -> VBoxContainer:
	var page := VBoxContainer.new()
	page.add_theme_constant_override("separation", 8)
	page.add_child(_group_header("Colour & size"))
	var g := _grid(3)
	_color_mode_button = _action_btn("Colour: Domain", "color_mode_toggle", "Colour nodes by corpus domain (desktop default), by community, or with Codescape's community palette")
	g.add_child(_color_mode_button)
	page.add_child(g)
	page.add_child(_group_header("Labels"))
	var budget := _stepper_row("LabelBudgetRow", "label_budget", "Labels", "How many node labels the headset shows at once (pinned ones come on top)")
	_label_ctl = budget.get_node("Value")
	page.add_child(budget)
	var text := _stepper_row("TextSizeRow", "label_text", "Text size", "Size of the node labels in the scene")
	_text_ctl = text.get_node("Value")
	page.add_child(text)
	set_label_controls(8, 1.0)
	page.add_child(_group_header("Filters"))
	# ADR-2183 D1: the quality filter greys nodes out, it never removes them on the
	# headset. Off by default, matching the desktop (ADR-2183 implementation notes).
	var quality := _press_fire(CheckButton.new()) as CheckButton
	quality.name = "QualityFilterToggle"
	quality.text = "Quality filter (greys nodes)"
	quality.custom_minimum_size.y = BTN_H
	quality.button_pressed = false
	quality.set_meta(HINT_META, "Grey out pages scored below 0.4 for this headset only")
	quality.toggled.connect(func(v: bool) -> void: control_pressed.emit("quality_filter:" + ("1" if v else "0")))
	page.add_child(quality)
	return page


# ADR-2189 Look: how it renders. Node and edge size gain, and Reduce motion.
func _build_look_page() -> VBoxContainer:
	var page := VBoxContainer.new()
	page.add_theme_constant_override("separation", 8)
	page.add_child(_group_header("Nodes"))
	var gn := _grid(3)
	gn.add_child(_action_btn("Node +", "node_size_plus", "Enlarge node markers"))
	gn.add_child(_action_btn("Node -", "node_size_minus", "Shrink node markers"))
	page.add_child(gn)
	page.add_child(_group_header("Edges"))
	var ge := _grid(3)
	ge.add_child(_action_btn("Edges +", "edges_plus", "Draw more of each volume's edges (heaviest first, up to the triangle budget)"))
	ge.add_child(_action_btn("Edges -", "edges_minus", "Draw fewer of each volume's edges; the header counts what is left out"))
	page.add_child(ge)
	page.add_child(_group_header("Animation"))
	page.add_child(_comfort_toggle("Reduce motion", "visual_motion", true, "Keep the scene calm"))
	page.add_child(_group_header("Status"))
	_controls_status = _mk_label("repelK --  restLen --  edges --  node x--", "Live physics & layout state")
	_controls_status.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	# Wrap at the page's real width, not at its narrowest child's (a wrapping Label
	# reports its height at its minimum width).
	_controls_status.custom_minimum_size = Vector2(STATUS_WRAP_W, 0)
	page.add_child(_controls_status)
	return page


# ADR-2189 System › Headset: headset-local interaction and cost settings (audit
# finding 13: dwell time; the desktop's xr.* settings are deleted and nothing here
# reads them).
func _build_headset_page() -> VBoxContainer:
	var page := VBoxContainer.new()
	page.add_theme_constant_override("separation", 8)
	page.add_child(_group_header("Headset"))
	var dwell := _stepper_row("DwellRow", "dwell", "Dwell", "How long a gaze must rest on a node to select it hands-free (400–800 ms)")
	_dwell_ctl = dwell.get_node("Value")
	page.add_child(dwell)
	var gh := _grid(3)
	_haptics_button = _action_btn("Haptics: On", "haptics_toggle", "Controller vibration on hover, grab and press")
	gh.add_child(_haptics_button)
	page.add_child(gh)
	_room_toggle = _press_fire(CheckButton.new()) as CheckButton
	_room_toggle.name = "RoomToggle"
	_room_toggle.text = "See the room"
	_room_toggle.custom_minimum_size.y = BTN_H
	_room_toggle.toggled.connect(func(v: bool) -> void: control_pressed.emit("passthrough:1" if v else "passthrough:0"))
	page.add_child(_room_toggle)
	set_passthrough(false, false)
	_build_voice_rows(page)
	page.add_child(_group_header("Performance"))
	page.add_child(_comfort_toggle("Low-cost visuals", "visual_quality", false, "Reduce visual cost for slower hardware"))
	set_headset_controls(600, true)
	return page


# Hold to talk (ADR-2262); voice_control.gd owns all of it.
func _build_voice_rows(page: VBoxContainer) -> void:
	page.add_child(_group_header("Voice"))
	var row := HBoxContainer.new()
	row.name = "VoiceRow"
	row.add_theme_constant_override("separation", 8)
	_voice_toggle = _press_fire(Button.new()) as Button
	_voice_toggle.name = "VoiceToggle"
	_voice_toggle.custom_minimum_size = Vector2(180, BTN_H)
	_voice_toggle.set_meta(HINT_META, "Let this headset hear commands while you hold the control. Off at every start. The sound goes to your VisionClaw server to be recognised; it is not kept")
	_voice_toggle.pressed.connect(func() -> void:
		control_pressed.emit("voice:%d" % (0 if _voice_on else 1)))
	row.add_child(_voice_toggle)
	_voice_hold = _press_fire(Button.new()) as Button
	_voice_hold.name = "VoiceHold"
	_voice_hold.text = "Hold to talk"
	_voice_hold.custom_minimum_size = Vector2(0, BTN_H)
	_voice_hold.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_voice_hold.set_meta(HINT_META, "Keep pressed while you speak, then let go. Say “help” for what can be said. Or click and hold the right stick")
	row.add_child(_voice_hold)
	page.add_child(row)
	_voice_line = _mk_label("", "What hold to talk is doing")
	_voice_line.name = "VoiceLine"
	_voice_line.add_theme_font_size_override("font_size", 18)
	_voice_line.clip_text = true
	_voice_line.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	page.add_child(_voice_line)
	set_voice_state(false, false, "")


# Names voice only while hold to talk can be used, so that the button promises nothing else.
func _show_mute_covers(voice: bool) -> void:
	if _mute_toggle != null:
		_mute_toggle.text = "Mute microphone (%s)" % ("voice and beat" if voice else "beat only")


## Shows Mute as it is, on its button and in the header of every page. Emits nothing.
func set_muted(on: bool) -> void:
	_muted = on
	_mute_toggle.set_pressed_no_signal(on)
	_refresh_mic_badge()


func set_voice_state(on: bool, ready_to_hear: bool, line: String) -> void:
	_voice_on = on
	_show_mute_covers(ready_to_hear)
	_style_toggle(_voice_toggle, "Voice", on)
	_voice_hold.disabled = not ready_to_hear
	_voice_line.text = line


## Whether the button is held now. It is let go when the ray leaves the panel or the page goes.
func voice_button_held() -> bool:
	return _voice_hold != null and _voice_hold.is_visible_in_tree() and not _voice_hold.disabled and _voice_hold.is_pressed()


## The header's badge shows on every page while the microphone hears for either purpose.
func set_voice_live(live: bool) -> void:
	_voice_live = live
	_refresh_mic_badge()


func _refresh_mic_badge() -> void:
	if _mic_badge == null:
		return
	_mic_badge.visible = _beat_mic_on or _voice_live or _muted
	var badge: String = "MIC MUTED" if _muted else ("● MIC voice" if _voice_live else _beat_badge)
	if _mic_badge.text != badge:
		_mic_badge.text = badge
		# Red is for a microphone that hears.
		_mic_badge.add_theme_color_override("font_color", EDGE_BADGE_COLOR if _muted else MIC_BADGE_COLOR)
		_mic_badge.set_meta(HINT_META, "Nothing in this headset can open the microphone. Turn Mute off on System › Connection" if _muted else MIC_HINT)


# A "Name −  value  +" row: emits control_pressed "<action>_minus" / "<action>_plus".
func _stepper_row(row_name: String, action: String, label: String, hint: String) -> HBoxContainer:
	var row := HBoxContainer.new()
	row.name = row_name
	row.custom_minimum_size = Vector2(0, BTN_H)
	row.add_theme_constant_override("separation", 8)
	var name_l := _mk_label(label, hint)
	name_l.custom_minimum_size = Vector2(180, 0)
	row.add_child(name_l)
	var minus := _action_btn("−", action + "_minus", "Less: " + hint)
	minus.custom_minimum_size = Vector2(BTN_H * 2, BTN_H)
	minus.size_flags_horizontal = Control.SIZE_FILL
	row.add_child(minus)
	var value := _mk_label("--", hint)
	value.name = "Value"
	value.custom_minimum_size = Vector2(150, 0)
	value.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	row.add_child(value)
	var plus := _action_btn("+", action + "_plus", "More: " + hint)
	plus.custom_minimum_size = Vector2(BTN_H * 2, BTN_H)
	plus.size_flags_horizontal = Control.SIZE_FILL
	row.add_child(plus)
	return row


func _comfort_toggle(text: String, action: String, on: bool, hint: String) -> CheckButton:
	var toggle := _press_fire(CheckButton.new()) as CheckButton
	toggle.text = text
	toggle.custom_minimum_size.y = BTN_H
	toggle.button_pressed = on
	toggle.set_meta(HINT_META, hint)
	toggle.toggled.connect(func(v: bool) -> void: control_pressed.emit(action + (":1" if v else ":0")))
	if action == "visual_motion":
		_motion_toggle = toggle
	else:
		_quality_toggle = toggle
	return toggle


## Encode › Labels readouts (GraphScene owns the values and their persistence).
func set_label_controls(budget: int, text_scale: float) -> void:
	if _label_ctl != null:
		_label_ctl.text = "%d" % budget
	if _text_ctl != null:
		_text_ctl.text = "%.2f×" % text_scale


## System › Headset readouts.
func set_headset_controls(dwell_ms: int, haptics_on: bool) -> void:
	if _dwell_ctl != null:
		_dwell_ctl.text = "%d ms" % dwell_ms
	if _haptics_button != null:
		_haptics_button.text = "Haptics: %s" % ("On" if haptics_on else "Off")


# ADR-141 constrained-layout controls. Split out of the Graph tab 2026-08-31:
# the combined page needed 1050px in a 532px host, hiding everything below the
# Planes group (the overflow guard warned, but only into the log). Both tabs
# now fit; keep the height arithmetic in mind before adding groups here.
func _build_layout_page() -> VBoxContainer:
	var page := VBoxContainer.new()
	page.add_theme_constant_override("separation", 8)
	# ADR-2189 §2: physics is one global document, so these say so.
	page.add_child(_scope_label())
	# ADR-141 Phase 1 — constrained-layout engine picker. Single cycling button
	# steps through the backend LayoutMode enum; graph_scene POSTs /api/layout/mode.
	# The knowledge graph, ontology and memory cloud are always apart (ADR-2135,
	# 2026-10-08), so there is no separation control on this page.
	page.add_child(_group_header("Mode"))
	var row := HBoxContainer.new()
	row.name = "LayoutModeRow"
	row.custom_minimum_size = Vector2(0, BTN_H)
	row.add_theme_constant_override("separation", 8)
	_layout_mode_button = _action_btn("Layout: Force", "layout_mode_cycle", "Cycle graph layout mode (force, hierarchical, radial, spectral, temporal, clustered)")
	row.add_child(_layout_mode_button)
	page.add_child(row)
	page.add_child(_group_header("Forces"))
	var g1 := _grid(3)
	g1.add_child(_action_btn("Reset Layout", "reset_layout", "Volumes back to the ring and default size; re-randomise positions & reset physics, for everyone (press twice)",
			"Press again to reset"))
	g1.add_child(_action_btn("Spread +", "spread_plus", "Push nodes apart (increase repulsion)"))
	g1.add_child(_action_btn("Spread -", "spread_minus", "Pull nodes together (decrease repulsion)"))
	page.add_child(g1)
	return page


# ADR-2170 / ADR-2178: the Gaussian splat scene group (Layers › Splat scene). Hidden
# until a scene is loaded, so the page costs nothing without one.
func _build_splat_group(page: VBoxContainer) -> void:
	# ADR-2170: enter the Gaussian splat scene. Hidden until a scene is loaded, so the page
	# costs nothing without one.
	_splat_header = _group_header("Splat scene")
	_splat_header.visible = false
	page.add_child(_splat_header)
	_splat_row = HBoxContainer.new()
	_splat_row.name = "SplatRow"
	_splat_row.visible = false
	_splat_button = _press_fire(Button.new()) as Button
	_splat_button.name = "SplatButton"
	_splat_button.text = "Enter Splat Scene"
	_splat_button.custom_minimum_size = Vector2(0, BTN_H)
	_splat_button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_splat_button.set_meta(HINT_META, "Step into the Gaussian splat scene; the graph volumes become portals. Leave returns to the ring")
	_splat_button.pressed.connect(func() -> void:
		emit_signal("control_pressed", "splat_leave" if _splat_entered else "splat_enter"))
	_splat_row.add_child(_splat_button)
	page.add_child(_splat_row)
	# ADR-2178: the staged scene at viewer scale with the ontology hanging inside it.
	# Shown only for a scene that carries a stage.
	_merge_row = HBoxContainer.new()
	_merge_row.name = "MergeRow"
	_merge_row.visible = false
	_merge_button = _press_fire(Button.new()) as Button
	_merge_button.name = "MergeButton"
	_merge_button.text = "Merge with Ontology"
	_merge_button.custom_minimum_size = Vector2(0, BTN_H)
	_merge_button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_merge_button.set_meta(HINT_META, "Walk the splat scene at life size with the ontology hanging between you and its focus; the other volumes hide until you leave")
	_merge_button.pressed.connect(func() -> void: emit_signal("control_pressed", "splat_merge"))
	_merge_row.add_child(_merge_button)
	for spec: Array in [["ScaleDown", "−", "splat_scale_down", "Make the merged scene smaller around you"],
			["ScaleUp", "+", "splat_scale_up", "Make the merged scene larger around you"]]:
		var b := _press_fire(Button.new()) as Button
		b.name = spec[0]
		b.text = spec[1]
		b.custom_minimum_size = Vector2(BTN_H, BTN_H)
		b.set_meta(HINT_META, spec[3])
		var act: String = spec[2]
		b.pressed.connect(func() -> void: emit_signal("control_pressed", act))
		_merge_row.add_child(b)
		if spec[0] == "ScaleDown":
			_scale_down = b
		else:
			_scale_up = b
	page.add_child(_merge_row)


# --- Forces tab (the physics `semantic` group) ---------------------------------
# A force selector, that force's enable toggle, and up to FORCE_ROWS stepper rows. All text comes
# from GraphParity via render_forces(); the controls and ranges come from the shared document
# (data/semantic_fields.json), so this page defines no force, label or range of its own.

const FORCE_ROWS: int = 4
var _forces_title: Label = null
var _forces_toggle: Button = null
var _forces_rows: Array = []   ## Array[Dictionary{box,name,value,minus,plus}]


func _build_forces_page() -> VBoxContainer:
	var page := VBoxContainer.new()
	page.add_child(_group_header("Semantic Forces"))

	var sel := HBoxContainer.new()
	sel.custom_minimum_size = Vector2(0, BTN_H)
	sel.add_theme_constant_override("separation", 8)
	sel.add_child(_action_btn("< Prev", "forces_prev", "Previous force"))
	_forces_title = Label.new()
	_forces_title.name = "ForceTitle"
	_forces_title.text = "…"
	_forces_title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_forces_title.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_forces_title.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	sel.add_child(_forces_title)
	sel.add_child(_action_btn("Next >", "forces_next", "Next force"))
	page.add_child(sel)

	_forces_toggle = _action_btn("…", "forces_toggle", "Switch this force on or off (applied by the GPU exactly as stored)")
	page.add_child(_forces_toggle)

	_forces_rows.clear()
	for i in FORCE_ROWS:
		var row := HBoxContainer.new()
		row.custom_minimum_size = Vector2(0, BTN_H)
		row.add_theme_constant_override("separation", 8)
		var name_l := Label.new()
		name_l.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		name_l.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		name_l.clip_text = true
		var value_l := Label.new()
		value_l.custom_minimum_size = Vector2(120, 0)
		value_l.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		value_l.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		var minus := _action_btn("−", "forces_step:%d:-1" % i, "Decrease")
		var plus := _action_btn("+", "forces_step:%d:1" % i, "Increase")
		minus.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
		plus.size_flags_horizontal = Control.SIZE_SHRINK_CENTER
		minus.custom_minimum_size = Vector2(72, BTN_H)
		plus.custom_minimum_size = Vector2(72, BTN_H)
		row.add_child(name_l)
		row.add_child(value_l)
		row.add_child(minus)
		row.add_child(plus)
		page.add_child(row)
		_forces_rows.append({"box": row, "name": name_l, "value": value_l, "minus": minus, "plus": plus})
		row.visible = false
	return page


## Show one force. `enabled` is true/false once the server's value is known, null before that.
## `rows` is [{label, value, hint}], at most FORCE_ROWS; unused rows are hidden.
func render_forces(group: String, index: int, total: int, enabled: Variant, rows: Array) -> void:
	if _forces_title == null:
		return
	_forces_title.text = "%s  (%d/%d)" % [group, index + 1, total]
	if enabled == null:
		_forces_toggle.text = "%s: …" % group
	else:
		_forces_toggle.text = "%s: %s" % [group, "On" if bool(enabled) else "Off"]
		_forces_toggle.add_theme_color_override("font_color", ACCENT if bool(enabled) else IDLE)
	for i in FORCE_ROWS:
		var r: Dictionary = _forces_rows[i]
		var live: bool = i < rows.size()
		(r["box"] as Control).visible = live
		if live:
			(r["name"] as Label).text = String(rows[i]["label"])
			(r["value"] as Label).text = String(rows[i]["value"])
			var hint: String = String(rows[i].get("hint", ""))
			(r["name"] as Label).set_meta(HINT_META, hint)



func _build_shapes_page() -> VBoxContainer:
	var page := VBoxContainer.new()
	page.add_theme_constant_override("separation", 6)
	page.add_child(_scope_label())
	page.add_child(_group_header("Shape: hierarchy & view"))
	var g2 := _grid(3)
	_hierarchy_button = _action_btn("Hierarchy: Off", "hierarchy_toggle", "Toggle the DAG radial rank-bias force (concentric shells)")
	_flat_toggle_button = _action_btn("View: 3D", "flat_toggle", "Toggle between full 3D and flat facing discs")
	_fold_plus_button = _action_btn("Fold + (L0)", "fold_plus", "Collapse detail up one fold level (denser)")
	_fold_minus_button = _action_btn("Fold -", "fold_minus", "Expand detail down one fold level")
	g2.add_child(_hierarchy_button)
	g2.add_child(_action_btn("Shells +", "shells_plus", "Increase spacing between hierarchy shells"))
	g2.add_child(_action_btn("Shells -", "shells_minus", "Decrease spacing between hierarchy shells"))
	g2.add_child(_flat_toggle_button)
	g2.add_child(_fold_plus_button)
	g2.add_child(_fold_minus_button)
	page.add_child(g2)

	page.add_child(_group_header("Planes"))
	var g_planes := _grid(3)
	_planes_toggle_button = _action_btn("Planes: Off", "planes_toggle", "Toggle the plane spring force that stratifies nodes into parallel planes by type")
	g_planes.add_child(_planes_toggle_button)
	g_planes.add_child(_action_btn("Plane Gap +", "plane_gap_plus", "Increase the gap between type planes"))
	g_planes.add_child(_action_btn("Plane Gap -", "plane_gap_minus", "Decrease the gap between type planes"))
	page.add_child(g_planes)

	# ADR-141 Phase 3 — radial-shell layout modes. Each button POSTs
	# /api/layout/radial via graph_scene; "Radial Off" disables the shell term.
	page.add_child(_group_header("Radial Shells"))
	# One row of four (beside the ADR-2189 rail the page is wide enough), so the
	# page keeps Hierarchy & View inside 532 px.
	var g_radial := _grid(4)
	g_radial.add_child(_action_btn("Radial: DAG", "radial_dag", "Concentric shells by DAG depth, centred on the origin"))
	g_radial.add_child(_action_btn("Radial: Type", "radial_type", "Concentric shells grouped by node type, centred on the origin"))
	g_radial.add_child(_action_btn("Ego Focus", "radial_ego", "Shells by hop-distance from the selected node — open a node's radial first"))
	g_radial.add_child(_action_btn("Radial Off", "radial_off", "Disable the radial shell force"))
	page.add_child(g_radial)

	# Directed-cycle overlay. The server finds the cycles (GET /api/analytics/cycles,
	# hierarchy edges); the toggle dims everything else and lights the cycle members.
	page.add_child(_group_header("Cycles"))
	var g_cycles := _grid(3)
	_cycles_button = _action_btn("Cycles: Off", "cycles_toggle", "Light nodes on a directed cycle (e.g. a subclass loop) and dim the rest")
	g_cycles.add_child(_cycles_button)
	g_cycles.add_child(_action_btn("Cycles: Refresh", "cycles_refresh", "Re-fetch the cycle report from the server after the graph changes"))
	# ADR-2164: cross-volume links (code → concept annotations, knowledge ↔ ontology
	# bridges). Shares the Cycles row so the page keeps its height.
	_links_button = _action_btn("Links: On" if _links_on else "Links: Off", "cross_links_toggle",
		"Cross-volume links: code annotations to concepts, and knowledge-ontology bridges")
	g_cycles.add_child(_links_button)
	page.add_child(g_cycles)
	return page


func _build_query_page() -> VBoxContainer:
	var page := VBoxContainer.new()
	page.add_theme_constant_override("separation", 8)
	# Two modes share the page: the desktop's graph query builder and memory
	# search (memory_search.gd). The mode row replaces the old 39 px header, so
	# graph mode is 522 px and memory mode stays inside 532 px (Invariant 5).
	var modes := _grid(2)
	modes.name = "QueryModeRow"
	_query_mode_graph_button = _press_fire(Button.new()) as Button
	_query_mode_graph_button.text = "Graph Query"
	_query_mode_graph_button.custom_minimum_size = Vector2(0, BTN_H)
	_query_mode_graph_button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_query_mode_graph_button.set_meta(HINT_META, "Build a pattern query over the knowledge graph")
	_query_mode_graph_button.pressed.connect(_show_query_mode.bind("graph"))
	_query_mode_memory_button = _press_fire(Button.new()) as Button
	_query_mode_memory_button.text = "Memory Search"
	_query_mode_memory_button.custom_minimum_size = Vector2(0, BTN_H)
	_query_mode_memory_button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_query_mode_memory_button.set_meta(HINT_META, "Search agent memory and draw the route through its top hits")
	_query_mode_memory_button.pressed.connect(_show_query_mode.bind("memory"))
	modes.add_child(_query_mode_graph_button)
	modes.add_child(_query_mode_memory_button)
	page.add_child(modes)
	_query_graph_box = _build_graph_query_box()
	page.add_child(_query_graph_box)
	_query_memory_box = _build_memory_search_box()
	page.add_child(_query_memory_box)
	_memory_keyboard_box = _build_memory_keyboard()
	page.add_child(_memory_keyboard_box)
	_show_query_mode("graph")
	return page


func _build_graph_query_box() -> VBoxContainer:
	var page := VBoxContainer.new()
	page.name = "GraphQuery"
	page.add_theme_constant_override("separation", 8)
	_query_summary_label = _mk_label("No active query", "Pattern of the query you are building")
	page.add_child(_query_summary_label)
	_query_count_label = _mk_label("—", "Live match count for the current pattern")
	page.add_child(_query_count_label)
	var region := _scroll_region(300)
	_query_vars_list = VBoxContainer.new()
	_query_vars_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_query_vars_list.add_child(_mk_label("(mark nodes from their own menu)", "Marked query variables appear here"))
	(region.get_meta("scroll") as ScrollContainer).add_child(_query_vars_list)
	page.add_child(region)
	var btns := _grid(2)
	var exec_enabled: bool = _execute_enabled()
	var exec := _press_fire(Button.new()) as Button
	exec.custom_minimum_size = Vector2(0, BTN_H)
	exec.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	if exec_enabled:
		exec.text = "Execute"
		exec.set_meta(HINT_META, "Run the query and jump to the results")
		exec.pressed.connect(func() -> void: emit_signal("query_execute_pressed"))
		if not _caps.is_empty() and not BackendCaps.supports(_caps, BackendCaps.PATTERN_QUERY):
			exec.disabled = true
			exec.set_meta(HINT_META, BackendCaps.UNSUPPORTED_HINT)
	else:
		exec.text = "Execute (soon)"
		exec.disabled = true
		exec.set_meta(HINT_META, "Query execution ships in a later phase")
	_query_exec_button = exec
	var clr := _press_fire(Button.new()) as Button
	clr.text = "Clear"
	clr.custom_minimum_size = Vector2(0, BTN_H)
	clr.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	clr.set_meta(HINT_META, "Clear all marked variables and the pattern")
	clr.pressed.connect(func() -> void: emit_signal("query_clear_pressed"))
	btns.add_child(exec)
	btns.add_child(clr)
	page.add_child(btns)
	return page


# Memory search (memory_search.gd owns the queries): a one-line caption, the
# preset list and the top hits, each list in a fixed-height scroll region.
func _build_memory_search_box() -> VBoxContainer:
	var box := VBoxContainer.new()
	box.name = "MemorySearch"
	box.add_theme_constant_override("separation", 6)
	_memory_search_status = _mk_label("Pick a query", "What was asked, how the sidecar answered, and what the drawn route is")
	_memory_search_status.name = "MemorySearchStatus"
	_memory_search_status.add_theme_font_size_override("font_size", MEMORY_ROUTE_FONT)
	_memory_search_status.autowrap_mode = TextServer.AUTOWRAP_OFF
	_memory_search_status.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_memory_search_status.clip_text = true
	box.add_child(_memory_search_status)
	_memory_type_button = _press_fire(Button.new()) as Button
	_memory_type_button.name = "MemoryTypeButton"
	_memory_type_button.text = "Type a query…"
	_memory_type_button.custom_minimum_size = Vector2(0, BTN_H)
	_memory_type_button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_memory_type_button.set_meta(HINT_META, "Open the keyboard and type your own memory question")
	_memory_type_button.pressed.connect(open_memory_keyboard)
	box.add_child(_memory_type_button)
	var presets := _scroll_region(MEMORY_PRESETS_H)
	presets.name = "MemoryPresets"
	_memory_preset_grid = _grid(2)
	_memory_preset_grid.add_theme_constant_override("v_separation", 6)
	(presets.get_meta("scroll") as ScrollContainer).add_child(_memory_preset_grid)
	box.add_child(presets)
	var hits := _scroll_region(MEMORY_HITS_H)
	hits.name = "MemoryHits"
	_memory_hit_list = VBoxContainer.new()
	_memory_hit_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_memory_hit_list.add_theme_constant_override("separation", 6)
	_memory_hit_list.add_child(_mk_label("Top hits appear here", "Press a hit to guide your eye to it in the memory cloud"))
	(hits.get_meta("scroll") as ScrollContainer).add_child(_memory_hit_list)
	box.add_child(hits)
	return box


# The on-screen keyboard (ADR-2136): an entry line, four rows of ten
# character keys (digits, QWERTY, the punctuation a memory question needs) and
# Cancel / Space / Delete / Search. Every key fires on press (Invariant 4) and
# carries a hint. It replaces the memory lists while open, so the page keeps
# its height inside the 532 px host (Invariant 5).
func _build_memory_keyboard() -> VBoxContainer:
	var box := VBoxContainer.new()
	box.name = "MemoryKeyboard"
	box.add_theme_constant_override("separation", 6)
	_memory_keyboard_entry = _mk_label("", "The memory question you are typing")
	_memory_keyboard_entry.name = "MemoryKeyboardEntry"
	_memory_keyboard_entry.custom_minimum_size = Vector2(0, BTN_H)
	_memory_keyboard_entry.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_memory_keyboard_entry.autowrap_mode = TextServer.AUTOWRAP_OFF
	_memory_keyboard_entry.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_memory_keyboard_entry.clip_text = true
	box.add_child(_memory_keyboard_entry)
	var keys := _grid(10)
	keys.name = "MemoryKeyboardKeys"
	keys.add_theme_constant_override("h_separation", 6)
	keys.add_theme_constant_override("v_separation", 6)
	for c: String in OnscreenKeyboard.character_keys():
		keys.add_child(_keyboard_key(c, c.to_upper() if c.length() == 1 else c, "Type “%s”" % c, 1.0))
	box.add_child(keys)
	var bottom := HBoxContainer.new()
	bottom.name = "MemoryKeyboardControls"
	bottom.add_theme_constant_override("separation", 6)
	bottom.add_child(_keyboard_key(OnscreenKeyboard.CANCEL, "Cancel", "Close the keyboard without searching", 1.2))
	var scope := _keyboard_key("scope", "", "Choose where to search: all of memory or one namespace", 2.4)
	scope.clip_text = true
	scope.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	bottom.add_child(scope)
	bottom.add_child(_keyboard_key(OnscreenKeyboard.SPACE, "Space", "Type a space", 2.2))
	bottom.add_child(_keyboard_key(OnscreenKeyboard.BACKSPACE, "Delete", "Delete the last character", 1.2))
	bottom.add_child(_keyboard_key(OnscreenKeyboard.ENTER, "Search →", "Search memory for what you typed", 1.6))
	box.add_child(bottom)
	_refresh_keyboard_entry()
	_refresh_scope_key()
	return box


func _keyboard_key(key: String, label: String, hint: String, stretch: float) -> Button:
	var b := _press_fire(Button.new()) as Button
	b.name = "Key_%s" % key
	b.text = label
	b.custom_minimum_size = Vector2(0, BTN_H)
	b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	b.size_flags_stretch_ratio = stretch
	b.focus_mode = Control.FOCUS_NONE
	b.set_meta(HINT_META, hint)
	b.pressed.connect(_on_keyboard_key.bind(key))
	_keyboard_buttons[key] = b
	return b


## Open the keyboard over the memory lists (the "Type a query" button).
func open_memory_keyboard() -> void:
	_keyboard.clear()
	_memory_typing = true
	_refresh_keyboard_entry()
	_show_query_mode("memory")


func _close_memory_keyboard() -> void:
	_memory_typing = false
	_show_query_mode(_query_mode)


## Where a typed query may search: "" (all of memory) and namespaces, with the
## index of the default. Keeps the current choice when it is still offered.
func set_memory_scopes(scopes: Array, default_index: int) -> void:
	var current: String = str(_memory_scopes[_memory_scope_index])
	_memory_scopes = scopes.duplicate() if not scopes.is_empty() else [""]
	var keep: int = _memory_scopes.find(current)
	_memory_scope_index = keep if keep > 0 else clampi(default_index, 0, _memory_scopes.size() - 1)
	_refresh_scope_key()


func _refresh_scope_key() -> void:
	var b: Button = _keyboard_buttons.get("scope")
	if b == null:
		return
	var ns: String = str(_memory_scopes[_memory_scope_index])
	b.text = "In: %s" % ("all memory" if ns.is_empty() else ns)


## One key press. Enter with text emits control_pressed
## "memory_typed:<scope>|<text>" (scope "" = all of memory; the keyboard has
## no "|" key) for GraphScene to hand to memory_search.gd, and closes the
## keyboard. The Scope key cycles where the query searches.
func _on_keyboard_key(key: String) -> void:
	if key == "scope":
		_memory_scope_index = (_memory_scope_index + 1) % _memory_scopes.size()
		_refresh_scope_key()
		return
	var r: Dictionary = _keyboard.press(key)
	match str(r["event"]):
		"submit":
			_close_memory_keyboard()
			emit_signal("control_pressed", "memory_typed:%s|%s" % [str(_memory_scopes[_memory_scope_index]), str(r["text"])])
		"cancel":
			_close_memory_keyboard()
		_:
			_refresh_keyboard_entry()


func _refresh_keyboard_entry() -> void:
	if _memory_keyboard_entry == null:
		return
	var t: String = _keyboard.text
	# "|" is the caret: only glyphs in the HUD font (test_hud_batching)
	_memory_keyboard_entry.text = ("%s|" % t) if not t.is_empty() else "| type a memory question…"
	_memory_keyboard_entry.add_theme_color_override("font_color", XRTheme.TEXT if not t.is_empty() else IDLE)


## "graph" or "memory": which half of the Query page shows. View state only.
## In memory mode the keyboard, while open, takes the lists' place.
func _show_query_mode(mode: String) -> void:
	_query_mode = mode
	if mode != "memory":
		_memory_typing = false
	if _query_graph_box != null:
		_query_graph_box.visible = mode == "graph"
	if _query_memory_box != null:
		_query_memory_box.visible = mode == "memory" and not _memory_typing
	if _memory_keyboard_box != null:
		_memory_keyboard_box.visible = mode == "memory" and _memory_typing
	for pair: Array in [[_query_mode_graph_button, "graph"], [_query_mode_memory_button, "memory"]]:
		if pair[0] != null:
			XRTheme.apply_tab(pair[0], mode == pair[1])
	call_deferred("_update_scroll_arrows")


## Preset buttons for memory search (labels in list order). Each press emits
## control_pressed "memory_preset:<index>".
func set_memory_presets(labels: Array) -> void:
	if _memory_preset_grid == null:
		return
	for b: Button in _memory_preset_buttons:
		b.queue_free()
	_memory_preset_buttons.clear()
	for i in labels.size():
		var b := _action_btn(_short(str(labels[i]), MEMORY_PRESET_CHARS), "memory_preset:%d" % i, "Search memory: %s" % str(labels[i]))
		b.add_theme_font_size_override("font_size", MEMORY_LIST_FONT)
		b.clip_text = true
		_memory_preset_grid.add_child(b)
		_memory_preset_buttons.append(b)
	call_deferred("_update_scroll_arrows")


## The search caption / progress / failure line.
func set_memory_search_status(text: String) -> void:
	if _memory_search_status != null:
		_memory_search_status.text = text


## Show a query's caption and hits ([{line, row}], row -1 = not sampled). Each
## press emits control_pressed "memory_hit:<index>".
func set_memory_hits(caption: String, hits: Array) -> void:
	set_memory_search_status(caption)
	if _memory_hit_list == null:
		return
	for c in _memory_hit_list.get_children():
		c.queue_free()
	_memory_hit_buttons.clear()
	for i in hits.size():
		var h: Dictionary = hits[i]
		var sampled: bool = int(h.get("row", -1)) >= 0
		var placed: bool = sampled or bool(h.get("has_position", false))
		var hint: String = "Guide your eye to this hit in the memory cloud" if sampled \
			else ("Outside the sample: guide your eye to where it lands (hollow ring)" if placed else "The server could not place this hit")
		var b := _action_btn(str(h.get("line", "")), "memory_hit:%d" % i, hint)
		b.add_theme_font_size_override("font_size", MEMORY_LIST_FONT)
		b.alignment = HORIZONTAL_ALIGNMENT_LEFT
		b.clip_text = true
		b.add_theme_color_override("font_color", XRTheme.TEXT if sampled else IDLE)
		_memory_hit_list.add_child(b)
		_memory_hit_buttons.append(b)
	if hits.is_empty():
		_memory_hit_list.add_child(_mk_label("No hits", "The sidecar returned nothing for this query"))
	call_deferred("_update_scroll_arrows")


func _short(s: String, n: int) -> String:
	return s if s.length() <= n else s.substr(0, n - 1) + "…"


func _build_pins_page() -> VBoxContainer:
	var page := VBoxContainer.new()
	page.add_theme_constant_override("separation", 8)
	page.add_child(_group_header("Pinned Nodes"))
	_pins_count_label = _mk_label("0 pinned", "Nodes you have pinned this session")
	page.add_child(_pins_count_label)
	_unpin_all_button = _action_btn("Unpin All", "unpin_all", "Release every node you pinned (hands them back to physics; press twice)",
			"Press again to unpin")
	page.add_child(_unpin_all_button)
	var region := _scroll_region(360)
	_pins_list = VBoxContainer.new()
	_pins_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_pins_list.add_child(_mk_label("(none pinned — a node you let go of rejoins the physics)", "Pinned node ids appear here"))
	(region.get_meta("scroll") as ScrollContainer).add_child(_pins_list)
	page.add_child(region)
	return page


# Swarm tab (ADR-140, Pillar 4 / P5): the roster of live agents — a status dot,
# name → target-node label, and the current task line, each row tap-to-teleport.
# GraphScene pushes the roster via set_swarm_roster(); this page is pure layout.
func _build_swarm_page() -> VBoxContainer:
	var page := VBoxContainer.new()
	page.add_theme_constant_override("separation", 8)
	page.add_child(_group_header("Agent Swarm"))
	_swarm_count_label = _mk_label("0 agents", "Live agents working the graph")
	page.add_child(_swarm_count_label)
	_demo_button = _action_btn("Start Agent Demo", "toggle_demo", "Run six agents through a live work loop on the graph (they appear and behave as real agents)")
	page.add_child(_demo_button)
	# Same switch and default (on) as the desktop Agents panel: off draws agents exactly
	# at the server position instead of gliding them to the node they work on.
	_agent_offsets_button = _action_btn("Agent Offsets: On", "agent_offsets_toggle", "Agents glide toward the node they work on. Off draws every agent exactly at its server position")
	page.add_child(_agent_offsets_button)
	var region := _scroll_region(320)
	_swarm_list = VBoxContainer.new()
	_swarm_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_swarm_list.add_child(_mk_label("(no agents active)", "Agents appear here as they work"))
	(region.get_meta("scroll") as ScrollContainer).add_child(_swarm_list)
	page.add_child(region)
	return page


func _swarm_status_color(status: int) -> Color:
	return SWARM_STATUS_COLORS.get(status, SWARM_STATUS_COLORS[0])


# Build one roster row: [● dot] [Name → Target] teleport button, with the task line
# beneath. Tap emits control_pressed("teleport:<agent_id>") — agent wire ids ARE
# node ids, so GraphScene's existing _teleport_to_node glide handles it unchanged.
func _mk_swarm_row(r: Dictionary) -> Control:
	var row := VBoxContainer.new()
	var head := HBoxContainer.new()
	head.add_theme_constant_override("separation", 6)
	var dot := Label.new()
	dot.text = "●"
	dot.add_theme_color_override("font_color", _swarm_status_color(int(r.get("status", 0))))
	head.add_child(dot)
	var aid := int(r.get("id", 0))
	var name_s: String = str(r.get("name", ""))
	if name_s == "":
		name_s = "agent %d" % aid
	var target_s: String = str(r.get("target", ""))
	var btn := _press_fire(Button.new()) as Button
	btn.text = "%s → %s" % [name_s, target_s if target_s != "" else "…"]
	btn.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	btn.set_meta(HINT_META, "Teleport to %s" % name_s)
	btn.pressed.connect(func() -> void: emit_signal("control_pressed", "teleport:%d" % aid))
	head.add_child(btn)
	row.add_child(head)
	var task_s: String = str(r.get("task", ""))
	if task_s != "":
		var silent: bool = int(r.get("status", 0)) == 4
		row.add_child(_mk_label(("    %s" if silent else "    ⚙ %s") % task_s, "Time since its last action" if silent else "Current task"))
	return row


## Populate the Swarm tab from the live agent roster. `rows` is an Array of
## Dictionaries {id:int, name:String, status:int, target:String, task:String}.
## Cheap — GraphScene calls this at ~4 Hz and only when the roster changed.
func set_swarm_roster(rows: Array) -> void:
	if _swarm_list == null:
		return
	for c in _swarm_list.get_children():
		c.queue_free()
	if _swarm_count_label != null:
		_swarm_count_label.text = "%d agent%s" % [rows.size(), "" if rows.size() == 1 else "s"]
	if rows.is_empty():
		_swarm_list.add_child(_mk_label("(no agents active)", "Agents appear here as they work"))
		call_deferred("_update_scroll_arrows")
		return
	for r: Variant in rows:
		_swarm_list.add_child(_mk_swarm_row(r as Dictionary))
	call_deferred("_update_scroll_arrows")


# Colour swatch key. One scroll region (like Help) so the page can never fall
# below the fold however many entries are added; the ▲▼ column appears only on
# overflow. Rows are [swatch…][label] pairs in a 2-column grid per section.
func _build_key_page() -> VBoxContainer:
	var page := VBoxContainer.new()
	page.add_theme_constant_override("separation", 6)
	page.add_child(_group_header("Colour Key"))
	var region := _scroll_region(KEY_REGION_H)
	var body := VBoxContainer.new()
	body.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	body.add_theme_constant_override("separation", 4)
	for section: Dictionary in _key_sections():
		var sub := Label.new()
		sub.text = String(section["title"])
		sub.add_theme_color_override("font_color", IDLE)
		body.add_child(sub)
		var g := _grid(2)
		for row: Array in section["rows"]:
			g.add_child(_key_row(row[0], String(row[1]), String(row[2])))
		body.add_child(g)
	(region.get_meta("scroll") as ScrollContainer).add_child(body)
	page.add_child(region)
	return page


# The key's content, grouped. Each row: [Array[Color] swatches, label, hover hint].
func _key_sections() -> Array:
	return [
		{"title": "Nodes — Colour: Domain (default)", "rows": _domain_key_rows()},
		{"title": "Nodes", "rows": [
			[[community_swatch(1), community_swatch(2), community_swatch(3), community_swatch(4)],
				"Community hue", "Colour: Community — each node takes a golden-ratio hue keyed by its community"],
			[[KEY_NO_COMMUNITY], "No community", "Colour: Community — a grey node is in no community"],
			[KEY_HULL_SWATCHES, "Cluster hulls", "Hulls: translucent shell around each server cluster (largest 32, at least 4 members)"],
			[[KEY_ANOMALY], "Anomaly (blends to red)", "Anomalous nodes blend toward warning red; brighter rim = higher centrality"],
			[[query_swatch(0), query_swatch(1), query_swatch(2), query_swatch(3)],
				"Query mark ?v1…?v8", "Nodes marked as query variables take a saturated palette colour and a rim flag"],
		]},
		{"title": "Agents — node halo and Swarm dot", "rows": [
			[[SWARM_STATUS_COLORS[0]], "Idle", "Agent with no active work"],
			[[SWARM_STATUS_COLORS[1]], "Working", "Agent acting on a node — a work beam links it to that node"],
			[[SWARM_STATUS_COLORS[2]], "Blocked / error", "Agent blocked or errored — needs attention"],
			[[SWARM_STATUS_COLORS[3]], "Done", "Agent finished or offline"],
			[[SWARM_STATUS_COLORS[4]], "No word", "Agent not heard from for over a minute — it may wait for its user, or have gone"],
		]},
		{"title": "Work beam — action (desktop colours)", "rows": [
			[[KEY_BEAM_ACTIONS[0]], "Query (thin probe)", "Agent reading a node"],
			[[KEY_BEAM_ACTIONS[1]], "Update", "Agent updating a node"],
			[[KEY_BEAM_ACTIONS[2]], "Create (widens in)", "Agent creating a node — the beam widens into it"],
			[[KEY_BEAM_ACTIONS[3]], "Delete (narrows in)", "Agent deleting a node — the beam narrows into it; blocked beams turn amber and slow"],
			[[KEY_BEAM_ACTIONS[4]], "Link (thick tie)", "Agent linking nodes"],
			[[KEY_BEAM_ACTIONS[5]], "Transform", "Agent transforming data"],
		]},
		{"title": "Memory bursts (RuVector access)", "rows": [
			[[KEY_BURST_STORE], "Store", "A memory was written — two rings punch outward"],
			[[KEY_BURST_RETRIEVE], "Retrieve", "A memory was read"],
			[[KEY_BURST_SEARCH], "Search", "A memory search — three wide rings"],
			[[KEY_BURST_LIST], "List", "Memories enumerated"],
			[[KEY_BURST_DELETE], "Delete (implodes)", "A memory was removed — the ring contracts"],
			[[KEY_BURST_ACCESS], "Other access", "Any other memory access; the namespace nudges the hue"],
		]},
		{"title": "Edges", "rows": [
			[[KEY_EDGE_FLOW], "Link", "Ordinary graph edge (brightens and dims a little; still under Reduced motion)"],
			[[KEY_EDGE_SUBCLASS], "Subclass-of", "Ontology subclass / hierarchy edge"],
			[[KEY_EDGE_INFERRED], "Inferred", "Edge inferred by the reasoner, not asserted"],
		]},
		{"title": "Pointer and panel", "rows": [
			[[KEY_RAY_IDLE], "Ray idle", "The ray of a controller or hand while it is tracked"],
			[[KEY_RAY_ACTIVE], "Ray firing", "The ray as you pull the trigger or pinch"],
			[[KEY_PANEL_HOVER], "Panel hover", "This panel when a controller or hand is near enough to grab it"],
			[[KEY_PANEL_GRAB], "Panel grabbed", "This panel while being carried"],
		]},
		{"title": "Agent avatars", "rows": [
			[[KEY_AVATAR_IDLE], "Idle", "Embodied agent at rest"],
			[[SWARM_STATUS_COLORS[1]], "Working", "Embodied agent busy"],
			[[KEY_AVATAR_AWAITING], "Awaiting input", "Embodied agent waiting on you"],
			[[KEY_AVATAR_SPEAKING], "Speaking", "Embodied agent talking"],
			[KEY_ROLE_COLORS, "Roles AR AN CO RE TE OP", "Architect cyan cage · Analyst amber ring · Coder blue chevrons · Reviewer magenta diamond · Tester green fins · Optimizer orange hoops"],
			[[KEY_BADGE], "Name +2", "Two more agents there, whose names have no room — look or point at one to read it"],
		]},
	]


# One key row: swatches then a label. Carries KEY_META (the label) and a hover hint.
func _key_row(colors: Array, label: String, hint: String) -> HBoxContainer:
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 6)
	row.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.set_meta(KEY_META, label)
	row.set_meta(HINT_META, hint)
	for c: Color in colors:
		var sw := ColorRect.new()
		sw.name = "Swatch"
		sw.color = c
		sw.custom_minimum_size = Vector2(SWATCH_PX, SWATCH_PX)
		sw.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		sw.mouse_filter = Control.MOUSE_FILTER_IGNORE
		row.add_child(sw)
	var l := Label.new()
	l.text = label
	l.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	l.mouse_filter = Control.MOUSE_FILTER_IGNORE
	row.add_child(l)
	return row


## Key rows for the domain palette: one per canonical domain plus the fallback.
func _domain_key_rows() -> Array:
	var rows: Array = []
	for r: Array in KEY_DOMAIN_SWATCHES:
		rows.append([[r[2]], String(r[1]), "Domain %s — highly connected nodes are a little lighter and more saturated" % String(r[0])])
	rows.append([[KEY_DOMAIN_FALLBACK], "Other / none", "Nodes with no or an unrecognised domain"])
	return rows


## Sample community colour for community `k` (k ≥ 1). Mirrors
## render_store::community_color (no anomaly).
static func community_swatch(k: int) -> Color:
	return Color.from_hsv(fmod(float(k) * GOLDEN_RATIO_CONJ, 1.0), 0.6, 0.95)


## Query-variable overlay colour for palette `slot`. Mirrors render_store::query_var_color.
static func query_swatch(slot: int) -> Color:
	return Color.from_hsv(fmod(float(slot % 8) * GOLDEN_RATIO_CONJ, 1.0), 0.85, 1.0)


func _build_session_page() -> VBoxContainer:
	var page := VBoxContainer.new()
	page.add_theme_constant_override("separation", 8)
	# The build stamp shares the header's row, so the page keeps its height.
	var header_row := HBoxContainer.new()
	header_row.name = "SessionHeaderRow"
	header_row.add_child(_group_header("Session"))
	_build_label = _mk_label(_build_text, "What is deployed: commit, export and library build times, backend in use")
	_build_label.name = "BuildStamp"
	_build_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_build_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_build_label.clip_text = true
	_build_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_build_label.add_theme_font_size_override("font_size", 13)
	header_row.add_child(_build_label)
	page.add_child(header_row)
	# Who is at a desk shares the room's row, so the page keeps its height.
	var room_row := HBoxContainer.new()
	room_row.name = "RoomRow"
	_room_label = _mk_label("Room: -", "Current room")
	_room_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_room_label.clip_text = true
	_room_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	room_row.add_child(_room_label)
	_people_label = _mk_label("", "People in this room who are at a desk")
	_people_label.name = "PeopleAtDesks"
	_people_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_people_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	_people_label.clip_text = true
	_people_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_people_label.visible = false
	room_row.add_child(_people_label)
	page.add_child(room_row)
	_room_entry = LineEdit.new()
	_room_entry.placeholder_text = "urn:visionclaw:room:sha256-12-..."
	_room_entry.custom_minimum_size = Vector2(0, BTN_H)
	_room_entry.set_meta(HINT_META, "Type or paste a room URN, then Join")
	page.add_child(_room_entry)
	var join := _press_fire(Button.new()) as Button
	join.text = "Join Room"
	join.custom_minimum_size = Vector2(0, BTN_H)
	join.set_meta(HINT_META, "Join the room in the field above")
	join.pressed.connect(_on_join_pressed)
	page.add_child(join)
	_mute_toggle = _press_fire(CheckButton.new()) as CheckButton
	_mute_toggle.name = "MuteToggle"
	_mute_toggle.custom_minimum_size = Vector2(0, BTN_H)
	_mute_toggle.set_meta(HINT_META, "While this is on, nothing in the headset opens the microphone, and what is being said is thrown away. Kept until you turn it off")
	_show_mute_covers(false)
	_mute_toggle.toggled.connect(_on_mute_toggled)
	page.add_child(_mute_toggle)
	# Reconnect sits beside the connection line it acts on, so the volume row below
	# fits the page beside the ADR-2189 rail.
	var status_row := HBoxContainer.new()
	status_row.name = "ConnectionStatusRow"
	_conn_status_label = _mk_label("Connection: off", "Graph socket state")
	_conn_status_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_conn_status_label.clip_text = true
	_conn_status_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	status_row.add_child(_conn_status_label)
	var server := _action_btn("Server…", "server_address", "Choose another server, or type its address")
	server.name = "ServerButton"
	server.size_flags_horizontal = Control.SIZE_FILL
	status_row.add_child(server)
	var reconnect := _press_fire(Button.new()) as Button
	reconnect.text = "Reconnect"
	reconnect.custom_minimum_size = Vector2(0, BTN_H)
	reconnect.set_meta(HINT_META, "Force-reconnect the graph & presence sockets")
	reconnect.pressed.connect(func() -> void: emit_signal("reconnect_pressed"))
	status_row.add_child(reconnect)
	page.add_child(status_row)
	# The focus, front and enter buttons and the volume toggles share one row so the
	# page keeps its height.
	var conn_row := HBoxContainer.new()
	_focus_button = _press_fire(Button.new()) as Button
	_focus_button.custom_minimum_size = Vector2(0, BTN_H)
	_focus_button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_focus_button.set_meta(HINT_META, "Focus the next volume: its server answers the global controls")
	_focus_button.pressed.connect(func() -> void:
		var i: int = VOLUME_IDS.find(_focused_volume)
		emit_signal("control_pressed", "volume_focus:%s" % VOLUME_IDS[(i + 1) % VOLUME_IDS.size()]))
	conn_row.add_child(_focus_button)
	# "Front" (UX feature 5): ease the focused volume to the 0° slot; the box
	# there takes the focused one's slot.
	_front_button = _press_fire(Button.new()) as Button
	_front_button.name = "FrontButton"
	_front_button.text = "Front"
	_front_button.custom_minimum_size = Vector2(0, BTN_H)
	_front_button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_front_button.set_meta(HINT_META, "Bring the focused volume to the front; the box there takes its place")
	_front_button.pressed.connect(func() -> void:
		emit_signal("control_pressed", "volume_front:%s" % _focused_volume))
	conn_row.add_child(_front_button)
	# "Enter" / "Leave" (ADR-2166): step into the focused volume's space (the
	# others become portals), or back out to the ring.
	_enter_button = _press_fire(Button.new()) as Button
	_enter_button.name = "EnterButton"
	_enter_button.text = "Enter"
	_enter_button.custom_minimum_size = Vector2(0, BTN_H)
	_enter_button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_enter_button.set_meta(HINT_META, "Enter the focused volume's space; the others become portals. Leave returns to the ring")
	_enter_button.pressed.connect(func() -> void:
		var st: Dictionary = _volume_states.get(_focused_volume, {})
		emit_signal("control_pressed", "volume_leave" if bool(st.get("entered", false)) else "volume_enter:%s" % _focused_volume))
	conn_row.add_child(_enter_button)
	page.add_child(conn_row)
	# The volume toggles share the row so the Session page keeps its height.
	var vol_row := conn_row
	for vid: StringName in VOLUME_IDS:
		var b := _press_fire(Button.new()) as Button
		b.custom_minimum_size = Vector2(0, BTN_H)
		b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		b.set_meta(HINT_META, "Show or hide the %s volume (a hidden volume stops drawing)" % vid)
		b.pressed.connect(func() -> void: emit_signal("control_pressed", "volume_toggle:%s" % vid))
		vol_row.add_child(b)
		_volume_buttons[vid] = b
	set_volume_state(_focused_volume, {})
	set_splat_state({})
	page.add_child(_build_beat_row())
	_debug_stats = _mk_label("FPS: --  MTP: --ms  Avatars: 0  Net: OFF", "Render & network diagnostics")
	_debug_stats.name = "DebugStats"
	page.add_child(_debug_stats)
	return page


# One compact row so the Session page stays inside the 532px host: the beat
# readout (source · bpm · confidence), Tap, the opt-in Mic toggle and the
# memory-burst toggle. GraphScene → beat_pulse.gd owns every effect.
func _build_beat_row() -> HBoxContainer:
	var row := HBoxContainer.new()
	row.name = "BeatRow"
	row.add_theme_constant_override("separation", 8)
	_beat_label = _mk_label("Beat: off", "Beat clock: source · tempo · confidence (desktop relay, tap tempo or mic)")
	_beat_label.name = "BeatStatus"
	_beat_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_beat_label.clip_text = true
	_beat_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	row.add_child(_beat_label)
	_beat_tap_button = _action_btn("Tap", "beat_tap", TAP_HINT_CONTROLLERS)
	_beat_tap_button.name = "BeatTap"
	_beat_tap_button.size_flags_horizontal = Control.SIZE_FILL
	row.add_child(_beat_tap_button)
	_beat_mic_button = _press_fire(Button.new()) as Button
	_beat_mic_button.name = "BeatMic"
	_beat_mic_button.custom_minimum_size = Vector2(0, BTN_H)
	_beat_mic_button.set_meta(HINT_META, "Listen for the beat with the microphone (off by default; nothing is recorded or sent)")
	_beat_mic_button.pressed.connect(func() -> void:
		emit_signal("control_pressed", "beat_mic:%d" % (0 if _beat_mic_on else 1)))
	row.add_child(_beat_mic_button)
	_bursts_button = _press_fire(Button.new()) as Button
	_bursts_button.name = "MemoryBursts"
	_bursts_button.custom_minimum_size = Vector2(0, BTN_H)
	_bursts_button.set_meta(HINT_META, "Show / hide memory access bursts (memory_flash)")
	_bursts_button.pressed.connect(func() -> void:
		_bursts_on = not _bursts_on
		_style_toggle(_bursts_button, "Bursts", _bursts_on)
		emit_signal("control_pressed", "memory_bursts:%d" % (1 if _bursts_on else 0)))
	row.add_child(_bursts_button)
	_style_toggle(_beat_mic_button, "Mic", false)
	_style_toggle(_bursts_button, "Bursts", true)
	return row


func _style_toggle(b: Button, label: String, on: bool) -> void:
	b.text = "%s %s" % [label, "☑" if on else "☐"]
	b.add_theme_color_override("font_color", ACCENT if on else IDLE)


func _build_help_page() -> VBoxContainer:
	var page := VBoxContainer.new()
	page.add_theme_constant_override("separation", 8)
	page.add_child(_group_header("Controls"))
	var region := _scroll_region(420)
	var rt := RichTextLabel.new()
	rt.bbcode_enabled = true
	rt.fit_content = true
	rt.scroll_active = false
	rt.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	rt.set_meta(HINT_META, "Everything a controller or a bare hand can do; follows what is in use")
	rt.text = _cheat_sheet_bbcode()
	_help_text = rt
	(region.get_meta("scroll") as ScrollContainer).add_child(rt)
	page.add_child(region)
	return page


## Tells the panel what is in use, so its help and hints name gestures or buttons to match.
func set_bare_hands(on: bool) -> void:
	_bare_hands = on
	if _help_text != null:
		_help_text.text = _cheat_sheet_bbcode()
	if _beat_tap_button != null:
		_beat_tap_button.set_meta(HINT_META, "Tap the beat" if on else TAP_HINT_CONTROLLERS)


func _hand_rows() -> Array[Array]:
	return [
		["[b][color=#79dfef]NODE[/color][/b]", ""],
		["Point at a node", "Show its name"],
		["Pinch on a node", "Select it; keep pinching to carry the node"],
		["…open your fingers", "Lets go; the node rejoins the physics"],
		["Pinch twice on a node", "Open its page card"],
		["Pinch on a link between boxes", "Go to the link's far end"],
		["Thumb to MIDDLE finger, node", "Its menu (mark variable…)"],
		["Thumb to MIDDLE finger, space", "Top nodes to teleport to"],
		["", ""],
		["[b][color=#79dfef]BOXES[/color][/b]", ""],
		["Pinch on a box frame", "Focus that box"],
		["Fist on a box frame", "Move the box"],
		["Fist on a corner handle", "Resize the box"],
		["", ""],
		["[b][color=#79dfef]GRAPH[/color][/b]", ""],
		["BOTH fists", "Seize the whole graph"],
		["  hands apart / together", "Scale"],
		["  twist your hands", "Rotate"],
		["  move hands together", "Carry"],
		["", ""],
		["[b][color=#79dfef]PANEL & MOVE[/color][/b]", ""],
		["Hold an open palm to your face", "Bring this panel in front of you"],
		["Fist on the panel itself", "Pick up & move the panel"],
		["Touch a button, or point and pinch", "Click it"],
		["Pinch and hold at the floor, then let go", "Teleport there"],
		["Pinch at nothing and pull sideways", "Turn"],
		["Turning, teleport, menus and this panel", "need your hand raised to about your chest"],
		["Voice (System › Headset): pinch and hold its button", "Speak a command, then let go"],
	]


func _cheat_sheet_bbcode() -> String:
	return _rows_bbcode(_hand_rows() if _bare_hands else _controller_rows())


func _controller_rows() -> Array[Array]:
	return [
		["[b][color=#79dfef]NODE[/color][/b]", ""],
		["Point at a node", "Show its name"],
		["Trigger on a node", "Select it; keep it pulled to carry the node"],
		["…release the trigger", "Lets go; the node rejoins the physics"],
		["Trigger — double-pull on a node", "Open its page card"],
		["Trigger on a link between boxes", "Go to the link's far end"],
		["Menu button (or A/X) on a node", "Node menu (mark variable…)"],
		["Menu button on empty space", "List of top nodes to teleport to"],
		["", ""],
		["[b][color=#79dfef]BOXES[/color][/b]", ""],
		["Trigger on a box frame", "Focus that box"],
		["One grip on a box frame", "Move the box"],
		["One grip on a corner handle", "Resize the box"],
		["", ""],
		["[b][color=#79dfef]GRAPH[/color][/b]", ""],
		["BOTH grips (two hands)", "Seize the whole graph"],
		["  hands apart / together", "Scale"],
		["  twist your hands", "Rotate"],
		["  move hands together", "Carry"],
		["", ""],
		["[b][color=#79dfef]PANEL & MOVE[/color][/b]", ""],
		["Hold the Menu button (or A/X)", "Bring this panel in front of you"],
		["One grip while near this panel", "Pick up & move the panel"],
		["Trackpad, or LEFT thumbstick", "Fly through the graph"],
		["RIGHT thumbstick sideways", "Turn"],
		["RIGHT thumbstick forward, then let go", "Teleport to the ring on the floor"],
		["Point at the panel + trigger", "Click a button"],
		["", ""],
		["[b][color=#79dfef]BEAT[/color][/b]", ""],
		["B/Y, or click the LEFT pad/stick centre", "Tap the tempo (Session tab shows it)"],
		["Click and HOLD the RIGHT pad/stick centre", "Speak a command, then let go (turn Voice on: System › Headset)"],
	]


func _rows_bbcode(rows: Array[Array]) -> String:
	var lines: Array[String] = []
	for r: Array in rows:
		if String(r[1]).is_empty():
			lines.append(String(r[0]))
		else:
			lines.append("%s  [color=#8fd0ff]→[/color]  %s" % [r[0], r[1]])
	return "\n".join(lines)


# --- Small builders ----------------------------------------------------------

func _mk_label(text: String, hint: String) -> Label:
	var l := Label.new()
	l.text = text
	if not hint.is_empty():
		l.set_meta(HINT_META, hint)
	return l


func _group_header(text: String) -> Label:
	var l := Label.new()
	l.text = text
	l.add_theme_color_override("font_color", ACCENT)
	return l


func _hsep() -> HSeparator:
	return HSeparator.new()


func _grid(cols: int) -> GridContainer:
	var g := GridContainer.new()
	g.columns = cols
	g.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	g.add_theme_constant_override("h_separation", 8)
	g.add_theme_constant_override("v_separation", 8)
	return g


# A button that re-broadcasts a named control_pressed intent (GraphScene owns the
# effect). Carries a hover hint and a ≥56px hit target.
# With `again`, the first press only relabels the button `again`; a second one does it.
func _action_btn(text: String, action: String, hint: String, again: String = "") -> Button:
	var b := _press_fire(Button.new()) as Button
	b.text = text
	b.custom_minimum_size = Vector2(0, BTN_H)
	b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	b.set_meta(HINT_META, hint)
	b.set_meta(HINT_BASE_META, hint)
	b.pressed.connect(func() -> void:
		if again.is_empty() or _second_press(b, again):
			emit_signal("control_pressed", action))
	if not _action_buttons.has(action):
		_action_buttons[action] = []
	(_action_buttons[action] as Array).append(b)
	_apply_cap_to_button(b, action)
	return b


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
	if _shared_timer != null:
		_shared_timer.stop()
	if _shared_armed != null:
		_shared_armed.text = _shared_armed_text
	_shared_armed = null


# Grey a control whose backend lacks the route, swapping its hint for the
# reason; restore both when the capability returns. Disabled, never hidden, so
# the 532 px page layout and the operator's muscle memory survive a switch.
func _apply_cap_to_button(b: Button, action: String) -> void:
	var allowed: bool = _caps.is_empty() or BackendCaps.action_allowed(_caps, action)
	b.disabled = not allowed
	b.set_meta(HINT_META, str(b.get_meta(HINT_BASE_META, "")) if allowed else BackendCaps.UNSUPPORTED_HINT)


## ADR-2143 A6: apply the active backend's capability table. Controls whose
## route the backend lacks are greyed with a hint; tabs with nothing left to
## press (Forces, Swarm, Pins on Codescape) leave the tab bar, and the view
## falls back to Graph if it was on one of them. Safe before pages exist: the
## table is cached and applied as each control is built.
func set_backend_capabilities(caps: Dictionary) -> void:
	_caps = caps.duplicate()
	for action: String in _action_buttons:
		# Pages are rebuilt (tab hide/show); drop buttons that went with them.
		var live: Array = []
		for b: Variant in _action_buttons[action]:
			if is_instance_valid(b):
				live.append(b)
				_apply_cap_to_button(b as Button, action)
		_action_buttons[action] = live
	var memory_ok: bool = BackendCaps.supports(_caps, BackendCaps.MEMORY_CLOUD)
	if _memory_type_button != null:
		_memory_type_button.disabled = not memory_ok
		_memory_type_button.set_meta(HINT_META, "Type a memory query" if memory_ok else BackendCaps.UNSUPPORTED_HINT)
	if not memory_ok and _memory_typing:
		_close_memory_keyboard()
	if _query_exec_button != null and _execute_enabled():
		var query_ok: bool = BackendCaps.supports(_caps, BackendCaps.PATTERN_QUERY)
		_query_exec_button.disabled = not query_ok
		_query_exec_button.set_meta(HINT_META, "Run the query and jump to the results" if query_ok else BackendCaps.UNSUPPORTED_HINT)
	var hidden: Array[String] = BackendCaps.hidden_tabs(_caps)
	# A section shows while any of its pages is supported (ADR-2189 sections hold pages).
	for sid: String in _tab_buttons:
		(_tab_buttons[sid] as Button).visible = not _section_pages_live(sid).is_empty()
	if hidden.has(_active_tab):
		_show_tab(DEFAULT_PAGE)
	else:
		_refresh_rail()
	call_deferred("_update_scroll_arrows")


## Tab ids currently hidden by the backend's capability table (tests, status).
func hidden_tabs() -> Array[String]:
	return BackendCaps.hidden_tabs(_caps)


# A stateful type show/hide toggle (Feature 3). Starts visible (accent tint). On
# press it flips its tracked bool, restyles ("Knowledge ☑" / "Knowledge ☐"), and
# emits control_pressed "type_toggle:<key>:<1|0>" so GraphScene drives the store.
func _type_toggle_btn(label: String, key: String) -> Button:
	var b := _press_fire(Button.new()) as Button
	b.custom_minimum_size = Vector2(0, BTN_H)
	b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	b.set_meta(HINT_META, "Show / hide all %s nodes" % label.to_lower())
	_style_type_toggle(b, label, true)
	b.pressed.connect(func() -> void:
		var now_visible: bool = not bool(_type_visible.get(key, true))
		_type_visible[key] = now_visible
		_style_type_toggle(b, label, now_visible)
		emit_signal("control_pressed", "type_toggle:%s:%d" % [key, 1 if now_visible else 0]))
	return b


func _style_type_toggle(b: Button, label: String, visible: bool) -> void:
	b.text = "%s %s" % [label, "☑" if visible else "☐"]
	b.add_theme_color_override("font_color", ACCENT if visible else IDLE)


# A fixed-height scroll region for a legitimately-unbounded list: an inner
# ScrollContainer (wand drag-scrolls it natively) plus a ▲/▼ button column for
# wand pointing. The wrapper HBox is what you add to the page; retrieve the inner
# ScrollContainer via `wrapper.get_meta("scroll")` to add content. The ▲▼ column
# is shown only when content overflows the container (see _update_scroll_arrows).
func _scroll_region(height: int) -> HBoxContainer:
	var wrap := HBoxContainer.new()
	wrap.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	wrap.custom_minimum_size = Vector2(0, height)
	wrap.add_theme_constant_override("separation", 6)
	var sc := ScrollContainer.new()
	sc.custom_minimum_size = Vector2(0, height)
	sc.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	sc.size_flags_vertical = Control.SIZE_EXPAND_FILL
	sc.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	wrap.add_child(sc)
	var arrows := VBoxContainer.new()
	arrows.add_theme_constant_override("separation", 6)
	var up := _press_fire(Button.new()) as Button
	up.text = "▲"
	up.custom_minimum_size = Vector2(72, BTN_H)
	up.set_meta(HINT_META, "Scroll up")
	up.pressed.connect(func() -> void: sc.scroll_vertical -= DOC_SCROLL_STEP)
	var dn := _press_fire(Button.new()) as Button
	dn.text = "▼"
	dn.custom_minimum_size = Vector2(72, BTN_H)
	dn.set_meta(HINT_META, "Scroll down")
	dn.pressed.connect(func() -> void: sc.scroll_vertical += DOC_SCROLL_STEP)
	arrows.add_child(up)
	arrows.add_child(dn)
	wrap.add_child(arrows)
	wrap.set_meta("scroll", sc)
	wrap.set_meta("arrows", arrows)
	_scroll_regions.append(wrap)
	return wrap


# Show a scroll region's ▲▼ column only when its content overflows the container.
# Cheap; called deferred on tab switch (and once after build).
func _update_scroll_arrows() -> void:
	for wrap: HBoxContainer in _scroll_regions:
		if not is_instance_valid(wrap):
			continue
		var sc: ScrollContainer = wrap.get_meta("scroll")
		var arrows: Control = wrap.get_meta("arrows")
		if sc == null or arrows == null or sc.get_child_count() == 0:
			continue
		var content_h: float = sc.get_child(0).get_combined_minimum_size().y
		arrows.visible = content_h > sc.size.y + 1.0


func _execute_enabled() -> bool:
	# query_builder.gd owns the EXECUTE_ENABLED gate (Execute is a stub until a
	# later phase). Matches the proven pre-redesign access pattern.
	return preload("res://scripts/query_builder.gd").EXECUTE_ENABLED


# --- Tab switching -----------------------------------------------------------

## Show a tab by id (graph|query|pins|session|help). Hides the others, highlights
## the active tab button, and runs the dev-only overflow guard for the shown page.
## Show HUD page `id` (a page id, e.g. "query"): selects the section that holds it
## and its rail entry. Kept for every caller that names a page.
func _show_tab(id: String) -> void:
	if not _pages.has(id):
		return
	_disarm_shared()
	_active_tab = id
	var sid: String = HudIa.section_of_page(id)
	if sid != "":
		_active_section = sid
		_section_page[sid] = id
	for pid: String in _pages:
		(_pages[pid] as Control).visible = pid == id
	for tid: String in _tab_buttons:
		var b: Button = _tab_buttons[tid]
		XRTheme.apply_tab(b, tid == _active_section)
	_refresh_rail()
	call_deferred("_check_overflow", id)
	call_deferred("_update_scroll_arrows")


## Open section `sid` at the page last shown in it, else its first page the
## backend supports.
func _show_section(sid: String) -> void:
	var pages: Array[String] = _section_pages_live(sid)
	if pages.is_empty():
		return
	var want: String = str(_section_page.get(sid, pages[0]))
	_show_tab(want if pages.has(want) else pages[0])


## The section's pages the backend does not hide (BackendCaps.hidden_tabs).
func _section_pages_live(sid: String) -> Array[String]:
	var hidden: Array[String] = BackendCaps.hidden_tabs(_caps)
	var out: Array[String] = []
	for pid: String in HudIa.pages_of(sid):
		if _pages.has(pid) and not hidden.has(pid):
			out.append(pid)
	return out


func _refresh_rail() -> void:
	var pages: Array[String] = _section_pages_live(_active_section)
	for i: int in range(_rail_buttons.size()):
		var rb: Button = _rail_buttons[i]
		if i < pages.size() and pages.size() > 1:
			rb.text = HudIa.rail_label(pages[i])
			rb.set_meta(&"page", pages[i])
			rb.set_meta(HINT_META, "Show %s" % rb.text)
			rb.visible = true
			XRTheme.apply_tab(rb, pages[i] == _active_tab)
		else:
			rb.visible = false


func _on_rail_pressed(i: int) -> void:
	var rb: Button = _rail_buttons[i]
	if rb.has_meta(&"page"):
		_show_tab(str(rb.get_meta(&"page")))


## The section and page on screen (tests, status).
func active_section() -> String:
	return _active_section


func active_page() -> String:
	return _active_tab


# Overlay shield: while a full-panel overlay (Document card or Intervention panel)
# is up, hide the tab root so a stray wand ray can't click a control BEHIND the
# overlay (the overlays previously only became visible, leaving the tabs live and
# clickable underneath). The active tab is preserved — restoring just re-shows the
# root with the same page selected.
func _refresh_overlay_shield() -> void:
	if _root == null:
		return
	var covered := (document_panel != null and document_panel.visible) \
		or _overlays.any(func(o: Control) -> bool: return o.visible)
	if _card_covered and not covered:
		_card_shown_ms = Time.get_ticks_msec()  # an approval card under it is now in reach
	_card_covered = covered
	var overlay_up := covered or (intervention_panel != null and intervention_panel.visible)
	if overlay_up:
		_disarm_shared()
	_root.visible = not overlay_up


## Puts another full-panel screen over the pages (the connection panel). Whoever shows or
## hides it calls `_refresh_overlay_shield`.
func add_overlay(overlay: Control) -> void:
	_overlays.append(overlay)
	hud_control.add_child(overlay)
	_refresh_overlay_shield()


## What the Session page says of the server beside on or off ("" for nothing).
func set_server_line(text: String) -> void:
	_server_line = text
	_update_conn_status_label()


## The Headset page's switch for seeing the room: `offered` is whether this headset can.
func set_passthrough(offered: bool, on: bool) -> void:
	_room_toggle.set_pressed_no_signal(on)
	_room_toggle.disabled = not offered
	_room_toggle.set_meta(HINT_META, "Show the room around you behind the graph" if offered \
			else "This headset does not offer its cameras to VisionClaw")


# Dev-only layout-overflow guard: warn ONCE per tab per session if a page's
# content min-height exceeds its host, so the pre-redesign "below the fold" bug
# (controls rendered past the viewport with no scroll) cannot silently return.
# ScrollContainers are exempt (their overflow is intentional). Stripped in release.
func _check_overflow(id: String) -> void:
	if not OS.is_debug_build() or _overflow_warned.has(id):
		return
	var page: Control = _pages.get(id, null)
	if page == null or _tabs_host == null:
		return
	var need: float = page.get_combined_minimum_size().y
	var have: float = _tabs_host.size.y
	if have > 1.0 and need > have + 1.0:
		_overflow_warned[id] = true
		push_warning("[HUD overflow] tab '%s' needs %.0fpx but page host is %.0fpx — content below the fold" % [id, need, have])


# --- Public API (signatures preserved) --------------------------------------

## Set by GraphScene on wire-up and on every volume or connection change:
## the focused volume and, per volume, {shown, online, name}. Drives the volume
## row's faces and the connection status line.
func set_volume_state(focused: StringName, states: Dictionary) -> void:
	_focused_volume = focused
	_volume_states = states
	for vid: StringName in _volume_buttons:
		var st: Dictionary = states.get(vid, {})
		# Short faces: five buttons share one row.
		var face: String = str(VOLUME_SHORT.get(vid, String(vid)))
		if not bool(st.get("shown", true)):
			face += " off"
		if st.has("online") and not bool(st["online"]):
			face += " ×"
		(_volume_buttons[vid] as Button).text = face
	var fst: Dictionary = states.get(focused, {})
	var fname: String = str(fst.get("name", String(focused).capitalize()))
	if _focus_button != null:
		_focus_button.text = "Focus: %s" % fname
	if _enter_button != null:
		_enter_button.text = "Leave" if bool(fst.get("entered", false)) else "Enter"
	_backend_line = "focus %s" % fname
	_update_conn_status_label()


## Cross-volume links on/off, shown on the Shapes page toggle.
func set_cross_links(on: bool) -> void:
	_links_on = on
	if _links_button != null:
		_links_button.text = "Links: On" if on else "Links: Off"


## Link layer counts for the debug strip: drawn / unresolved / over the cap.
func set_link_counts(drawn: int, unresolved: int, overflow: int) -> void:
	_link_counts = Vector3i(drawn, unresolved, overflow)


## The build stamp line (scripts/build_stamp.gd), shown in the Session header.
func set_build_info(text: String) -> void:
	_build_text = text
	if _build_label != null:
		_build_label.text = text


func build_info() -> String:
	return _build_text


func _update_conn_status_label() -> void:
	if _conn_status_label == null:
		return
	var state: String = "Connection: on" if _connected else "Connection: off"
	if not _server_line.is_empty():
		state += " (%s)" % _server_line
	var text: String = state if _backend_line.is_empty() else "%s · %s" % [state, _backend_line]
	if not _selection_line.is_empty():
		text += " · %s" % _selection_line
	_conn_status_label.text = text


## The info line for the selected node (UX feature 2): `volume_name` is the
## volume's display name, `label` the node's label from that volume's own
## connection. An empty `label` clears it. Called on selection changes only.
func set_selection_info(volume_name: String, label: String) -> void:
	_selection_line = "" if label.is_empty() else "sel %s: %s" % [volume_name, label]
	_update_conn_status_label()


## The current selection line ("" when nothing is selected). For tests.
func selection_line() -> String:
	return _selection_line

## Set by GraphScene after each control press: the current physics params, edge
## count and node-size factor. Called on press only — no per-frame cost.
func set_controls_status(text: String) -> void:
	if _controls_status != null:
		_controls_status.text = text


## Show a transient operator notice in the bottom strip on every tab (e.g. a
## server write the backend rejected). Overrides the hover hint for `seconds`.
func flash_notice(text: String, seconds: float = NOTICE_SEC) -> void:
	_notice_text = text
	_notice_until_ms = Time.get_ticks_msec() + int(maxf(seconds, 0.0) * 1000.0)


## Whether a flashed notice is still on screen. Public-ish for tests.
func _notice_active() -> bool:
	return not _notice_text.is_empty() and Time.get_ticks_msec() < _notice_until_ms


## The shown route's sidecar agreement line (memory_cloud_layer.gd
## agreement_line); "" hides the row.
func set_memory_route_line(text: String) -> void:
	if _memory_route_label == null:
		return
	_memory_route_label.text = text
	_memory_route_label.visible = not text.is_empty()


## Memory-cloud button state: `label` is the layer's status ("Memory: 6000",
## "Memory: Locked", …), `colour_mode` its colour mode name.
func set_memory_cloud_state(on: bool, label: String, colour_mode: String) -> void:
	if _memory_cloud_button != null:
		_memory_cloud_button.text = label
		_memory_cloud_button.add_theme_color_override("font_color", ACCENT if on else IDLE)
	if _memory_colour_button != null:
		_memory_colour_button.text = "Cloud: %s" % colour_mode


## Reflect the Hierarchy/View toggle state and pinned-node count on the button
## faces + Pins tab. Press-only, no per-frame cost.
func set_control_states(hierarchy_on: bool, is_flat: bool, pinned_count: int, planes_on: bool = false) -> void:
	if _planes_toggle_button != null:
		_planes_toggle_button.text = "Planes: On" if planes_on else "Planes: Off"
		_planes_toggle_button.add_theme_color_override("font_color", ACCENT if planes_on else IDLE)
	if _hierarchy_button != null:
		_hierarchy_button.text = "Hierarchy: On" if hierarchy_on else "Hierarchy: Off"
		_hierarchy_button.add_theme_color_override("font_color", ACCENT if hierarchy_on else IDLE)
	if _flat_toggle_button != null:
		_flat_toggle_button.text = "View: Flat" if is_flat else "View: 3D"
		_flat_toggle_button.add_theme_color_override("font_color", ACCENT if is_flat else IDLE)
	if _unpin_all_button != null:
		var face: String = "Unpin All (%d)" % pinned_count if pinned_count > 0 else "Unpin All"
		if _unpin_all_button == _shared_armed:
			_shared_armed_text = face
		else:
			_unpin_all_button.text = face
	if _pins_count_label != null:
		_pins_count_label.text = "%d pinned" % pinned_count


## WP1/WP4: reflect the colour mode (0 domain, 1 community, 2 codescape) and hull
## source (0 off, 1 clusters, 2 communities) on the Graph-page button faces.
func set_visual_modes(color_mode: int, hull_source: int, hull_count: int = -1) -> void:
	if _color_mode_button != null:
		_color_mode_button.text = ["Colour: Domain", "Colour: Community", "Colour: Codescape"][clampi(color_mode, 0, 2)]
	if _hulls_button != null:
		var label: String = ["Hulls: Off", "Hulls: Clusters", "Hulls: Communities"][clampi(hull_source, 0, 2)]
		if hull_source > 0 and hull_count >= 0:
			label += " (%d)" % hull_count
		_hulls_button.text = label
		_hulls_button.add_theme_color_override("font_color", ACCENT if hull_source > 0 else IDLE)


## Reflect the directed-cycle overlay on the Cycles button face: off, fetching, or
## on with the number of nodes on a cycle.
func set_cycles_state(on: bool, pending: bool, cyclic_count: int) -> void:
	if _cycles_button != null:
		if pending:
			_cycles_button.text = "Cycles: ..."
		elif on:
			_cycles_button.text = "Cycles: On (%d)" % cyclic_count
		else:
			_cycles_button.text = "Cycles: Off"
		_cycles_button.add_theme_color_override("font_color", ACCENT if on else IDLE)


## Reflect the active layout mode on the Layout Mode cycling button face.
func set_layout_mode_label(mode_label: String) -> void:
	if _layout_mode_button != null:
		_layout_mode_button.text = "Layout: %s" % mode_label


## Reflect the fold-ladder level (Wave 3) on the Fold +/- button faces. `level`
## is clamped [0,3]; Fold + disables at the top of the ladder, Fold - at ∅.
func set_fold_state(level: int) -> void:
	if _fold_plus_button != null:
		_fold_plus_button.text = "Fold + (L%d)" % level
		_fold_plus_button.disabled = level >= 3
	if _fold_minus_button != null:
		_fold_minus_button.disabled = level <= 0


## Show/refresh the query preview. `summary` e.g. "2 vars · 1 edge". `count` < 0
## means unknown (—); `pending` shows the counting spinner; `truncated` renders a
## floor (≥ N) because the server scan hit its cap.
func set_query_preview(summary: String, count: int, pending: bool, truncated: bool) -> void:
	if _query_summary_label != null:
		_query_summary_label.text = summary
	if _query_count_label != null:
		if pending:
			_query_count_label.text = "… counting"
		elif count < 0:
			_query_count_label.text = "—"
		elif truncated:
			_query_count_label.text = "≥ %d matches" % count
		else:
			_query_count_label.text = "%d matches" % count


## Clear the query preview (no active query).
func hide_query_preview() -> void:
	if _query_summary_label != null:
		_query_summary_label.text = "No active query"
	if _query_count_label != null:
		_query_count_label.text = "—"


## Optional hook for the query-builder flagship (task #18): populate the marked-
## variable rows. Each entry is a Dictionary {var: String, label: String}. Safe to
## omit — the list shows a placeholder until called.
func set_marked_vars(rows: Array) -> void:
	if _query_vars_list == null:
		return
	for c in _query_vars_list.get_children():
		c.queue_free()
	if rows.is_empty():
		_query_vars_list.add_child(_mk_label("(mark nodes from their own menu)", "Marked query variables appear here"))
		call_deferred("_update_scroll_arrows")
		return
	for r: Variant in rows:
		if typeof(r) != TYPE_DICTIONARY:
			continue
		var v := str((r as Dictionary).get("var", "?"))
		var lbl := str((r as Dictionary).get("label", ""))
		_query_vars_list.add_child(_mk_label("?%s  ·  %s" % [v, lbl], "Marked variable %s" % v))
	# List height changed → recompute ▲▼ visibility once the new rows have laid out.
	call_deferred("_update_scroll_arrows")


## Optional hook: populate the Pins tab list from the pinned node ids. Cheap —
## call on pin/unpin only. Rows show the id (label lookup stays GraphScene-side).
func set_pinned_ids(ids: Array) -> void:
	if _pins_list == null:
		return
	for c in _pins_list.get_children():
		c.queue_free()
	if ids.is_empty():
		_pins_list.add_child(_mk_label("(none pinned — a node you let go of rejoins the physics)", "Pinned node ids appear here"))
		call_deferred("_update_scroll_arrows")
		return
	for id: Variant in ids:
		_pins_list.add_child(_mk_label("• node %d" % int(id), "Pinned node %d — Unpin All releases it" % int(id)))
	# List height changed → recompute ▲▼ visibility once the new rows have laid out.
	call_deferred("_update_scroll_arrows")


# --- Document view (double-click node → narrativegoldmine page card) ----------

## Open the document view for `slug`, fetching its narrativegoldmine page JSON.
## `title` is the node label shown while loading. Wand-clickable Close/scroll.
func show_document(title: String, slug: String) -> void:
	_doc_title = title
	if document_panel != null:
		document_panel.visible = true
	_refresh_overlay_shield()
	if doc_title_label != null:
		doc_title_label.text = title
	if doc_text != null:
		doc_text.text = "[i]Loading…[/i]"
	if doc_scroll != null:
		doc_scroll.scroll_vertical = 0
	if doc_http == null:
		return
	doc_http.cancel_request()
	var url := "%s%s.json" % [NG_PAGE_BASE, slug.uri_encode()]
	var err := doc_http.request(url)
	if err != OK:
		if doc_text != null:
			doc_text.text = "[i]Could not reach the page service.[/i]"


func hide_document() -> void:
	if document_panel != null:
		document_panel.visible = false
	_refresh_overlay_shield()


func _on_doc_completed(
	result: int,
	response_code: int,
	_headers: PackedStringArray,
	body: PackedByteArray
) -> void:
	if doc_text == null:
		return
	var ok := result == HTTPRequest.RESULT_SUCCESS and response_code >= 200 and response_code < 300
	if not ok:
		doc_text.text = "[i]No linked page.[/i]"
		return
	var parsed: Variant = JSON.parse_string(body.get_string_from_utf8())
	if typeof(parsed) != TYPE_DICTIONARY:
		doc_text.text = "[i]No linked page.[/i]"
		return
	doc_text.text = render_ng_card(_doc_title, parsed)


## Pure builder: narrativegoldmine page Dictionary → BBCode card. Total — never
## errors on missing/oddly-typed fields; unknown sections are skipped.
func render_ng_card(fallback_title: String, data: Dictionary) -> String:
	var lines: Array = []
	var title: String = _dict_str(data, "title", fallback_title)
	lines.append("[font_size=34][b]%s[/b][/font_size]" % _bb(title))
	var sub: Array = []
	var domain := _dict_str(data, "domain", "")
	if domain != "":
		sub.append(domain)
	var entity := _dict_str(data, "entityType", "")
	if entity != "":
		sub.append(entity)
	var maturity := _dict_str(data, "maturity", "")
	if maturity != "":
		sub.append(maturity)
	if data.has("qualityScore") and (data["qualityScore"] is float or data["qualityScore"] is int):
		sub.append("quality %.2f" % float(data["qualityScore"]))
	if not sub.is_empty():
		lines.append("[color=#8fa6c8]%s[/color]" % _bb(" · ".join(sub)))
	var definition := _dict_str(data, "definition", "")
	if definition != "":
		lines.append("")
		lines.append(_bb(definition))
	var rels: Array = _rel_lines(data.get("relationships", []))
	if not rels.is_empty():
		lines.append("")
		lines.append("[b]Relationships[/b]")
		for r: String in rels:
			lines.append("  • %s" % _bb(r))
	var wl: Array = _link_chips(data.get("wikilinks", []), 10)
	var bl: Array = _link_chips(data.get("backlinks", []), 10)
	if not wl.is_empty() or not bl.is_empty():
		lines.append("")
		lines.append("[b]Links[/b]")
		if not wl.is_empty():
			lines.append("[color=#7fd0ff]→[/color] " + " ".join(wl))
		if not bl.is_empty():
			lines.append("[color=#c8a0ff]←[/color] " + " ".join(bl))
	return "\n".join(lines)


func _link_chips(arr: Variant, cap: int) -> Array:
	var out: Array = []
	if not (arr is Array):
		return out
	var items: Array = arr
	var n: int = items.size()
	var shown: int = mini(n, cap)
	for i: int in range(shown):
		var name := _any_name(items[i])
		if name != "":
			out.append("[color=#cfe3ff]%s[/color]" % _bb(name))
	if n > cap:
		out.append("[i]+%d more[/i]" % (n - cap))
	return out


func _rel_lines(arr: Variant) -> Array:
	var out: Array = []
	if not (arr is Array):
		return out
	var items: Array = arr
	for i: int in range(mini(items.size(), 15)):
		var it: Variant = items[i]
		if it is String:
			if it != "":
				out.append(it)
		elif it is Dictionary:
			var pred := _dict_str(it, "predicate", _dict_str(it, "relation", _dict_str(it, "type", "")))
			var tgt := _dict_str(it, "target", _dict_str(it, "object", _dict_str(it, "value", "")))
			if pred != "" and tgt != "":
				out.append("%s → %s" % [pred, tgt])
			elif tgt != "":
				out.append(tgt)
			elif pred != "":
				out.append(pred)
	return out


func _any_name(v: Variant) -> String:
	if v is String:
		return v
	if v is Dictionary:
		return _dict_str(v, "title", _dict_str(v, "label", _dict_str(v, "slug", "")))
	return ""


func _dict_str(d: Dictionary, key: String, fallback: String) -> String:
	if d.has(key) and d[key] is String:
		return d[key]
	return fallback


# Escape BBCode-significant '[' so page content can't inject tags.
func _bb(s: String) -> String:
	return s.replace("[", "[lb]")


func _process(delta: float) -> void:
	# Header + Session diagnostics (per-frame, cheap).
	# FPS is sampled at most every FPS_REFRESH_MS and shown only when the integer
	# changes; the other diagnostics update as they change. Label skips identical
	# text, so an unchanged readout costs no HUD render.
	var now_ms: int = Time.get_ticks_msec()
	if now_ms >= _fps_next_ms:
		_fps_next_ms = now_ms + FPS_REFRESH_MS
		var fps: int = int(Engine.get_frames_per_second())
		if _fps_header != null and fps != _fps_shown:
			_fps_header.text = "FPS %d" % fps
		_fps_shown = fps
	if _debug_stats != null:
		_debug_stats.text = "FPS: %d  MTP: %.1fms  Avatars: %d  Net: %s  Links: %d/%d/%d" % [
			maxi(_fps_shown, 0), _mtp_ms, _avatar_count, "OK" if _connected else "OFF",
			_link_counts.x, _link_counts.y, _link_counts.z,
		]
	# Hover-hint bar: resolve the control under the (synthetic) wand pointer via
	# gui_get_hovered_control — which the pushed InputEventMouseMotion updates, so
	# it tracks the ray. Godot's idle tooltip never fires for our synthetic pointer,
	# hence this custom always-visible bar.
	if _hint_bar != null:
		var notice := _notice_active()
		if notice != _hint_bar_notice_mode:
			_hint_bar_notice_mode = notice
			_hint_bar.add_theme_color_override("font_color", NOTICE_COLOR if notice else ACCENT)
		var hint: String = "" if notice else _resolve_hint()
		var credits: bool = not notice and hint == HINT_DEFAULT and not _credits_line.is_empty()
		if credits != _credits_font_on:
			_credits_font_on = credits
			# The credits are longer than a hint: one line at a smaller size.
			if credits:
				_hint_bar.add_theme_font_size_override("font_size", CREDITS_FONT)
			else:
				_hint_bar.remove_theme_font_size_override("font_size")
		_hint_bar.text = ("⚠ " + _notice_text) if notice else (_credits_line if credits else "ⓘ " + hint)
	# The hint strip is hidden with the pages while a case is open, so its card says it.
	if attribution_notice != null and intervention_panel.visible:
		var line: String = "⚠ " + _notice_text if _notice_active() else HEADSET_DECISION_NOTICE
		if attribution_notice.text != line:
			attribution_notice.text = line
	# Ambient ACSP glow: pulse amber while cases are open, transparent when clear.
	if acsp_glow != null:
		if _open_case_count > 0:
			_pulse_time += delta
			var a: float = 0.2 + 0.25 * (0.5 + 0.5 * sin(_pulse_time * 3.0))
			acsp_glow.color = Color(ACSP_GLOW_COLOR.r, ACSP_GLOW_COLOR.g, ACSP_GLOW_COLOR.b, a)
		else:
			acsp_glow.color = Color(ACSP_GLOW_COLOR.r, ACSP_GLOW_COLOR.g, ACSP_GLOW_COLOR.b, 0.0)


# Walk from the hovered control up its ancestors to the nearest node carrying a
# "hint" meta; fall back to the default. Public-ish for tests.
func _resolve_hint() -> String:
	if hud_control == null:
		return HINT_DEFAULT
	var vp := hud_control.get_viewport()
	if vp == null:
		return HINT_DEFAULT
	var node: Node = vp.gui_get_hovered_control()
	while node != null:
		if node.has_meta(HINT_META):
			return str(node.get_meta(HINT_META))
		node = node.get_parent()
	return HINT_DEFAULT


## ADR-2170: the splat credits line ("" hides it). Shown on the resting hint line.
func set_credits(line: String) -> void:
	_credits_line = line


## The credits line now set.
func credits_line() -> String:
	return _credits_line


## ADR-2170: {available, entered} for the Layout page's splat button. The row appears
## once a splat scene is loaded.
## {enabled, available, entered, loading, failure} from GraphScene (ADR-2170). The Session
## toggle always shows; the Layout page's group shows while the scene is on, with its
## Enter button live only once a variant has loaded.
func set_splat_state(st: Dictionary) -> void:
	var enabled: bool = bool(st.get("enabled", false))
	var available: bool = bool(st.get("available", false))
	var failure: String = str(st.get("failure", ""))
	var loading: bool = bool(st.get("loading", false))
	_splat_entered = bool(st.get("entered", false))
	if _splat_toggle != null:
		var face := "Splat off"
		if enabled:
			face = "Splat ×" if not failure.is_empty() else ("Splat …" if loading else "Splat")
		_splat_toggle.text = face
	if _splat_header != null:
		_splat_header.visible = enabled
		_splat_row.visible = enabled
		_splat_button.disabled = not available
		if available:
			_splat_button.text = "Leave Splat Scene" if _splat_entered else "Enter Splat Scene"
		elif not failure.is_empty():
			_splat_button.text = "Splat scene failed: %s" % failure.left(48)
		else:
			_splat_button.text = "Loading splat scene…"
	if _merge_row != null:
		var merged: bool = bool(st.get("merged", false))
		_merge_row.visible = enabled and available and bool(st.get("stageable", false))
		_merge_button.disabled = _splat_entered
		var mult: float = float(st.get("scale_mult", 1.0))
		if merged:
			_merge_button.text = "Leave Merged Space (×%s, %.2f m/u)" % [_fmt_mult(mult), float(st.get("metres_per_unit", 0.0))]
		else:
			_merge_button.text = "Merge with Ontology (×%s)" % _fmt_mult(mult)
		_scale_down.disabled = not merged
		_scale_up.disabled = not merged
		if _splat_row != null and merged:
			_splat_button.disabled = true


static func _fmt_mult(m: float) -> String:
	return str(snappedf(m, 0.01)).trim_suffix(".0")


func set_avatar_count(count: int) -> void:
	_avatar_count = count


## Who is in the room at a desk; they have no avatar to be seen by.
func set_people_at_desks(names: PackedStringArray) -> void:
	if _people_label == null:
		return
	var text: String = "" if names.is_empty() else "At desks: %s" % ", ".join(names)
	if _people_label.text != text:
		_people_label.text = text
	_people_label.visible = text != ""


func people_line() -> String:
	return _people_label.text if _people_label != null else ""


func set_mtp_ms(ms: float) -> void:
	_mtp_ms = ms


func _on_connection_status(connected: bool) -> void:
	_connected = connected
	if _conn_dot != null:
		_conn_dot.text = "● OK" if connected else "● OFF"
		_conn_dot.add_theme_color_override("font_color",
			Color(0.4, 0.85, 0.45) if connected else Color(0.9, 0.35, 0.3))
	_update_conn_status_label()


func _on_join_pressed() -> void:
	if _room_entry == null:
		return
	var urn := _room_entry.text.strip_edges()
	if urn.is_empty():
		push_warning("Empty room URN")
		return
	emit_signal("join_requested", urn)
	var label := "Room: %s" % urn
	if _room_label != null:
		_room_label.text = label
	if _room_header != null:
		_room_header.text = label


## Dropped-edge readout (ADR-2188 D2): `text` from OverviewLod.edge_readout, empty
## to hide. Unchanged text costs no HUD render (the Label skips identical text).
func set_edge_readout(text: String) -> void:
	if _edge_badge == null:
		return
	if _edge_badge.text != text:
		_edge_badge.text = text
	_edge_badge.visible = not text.is_empty()


func edge_readout() -> String:
	return _edge_badge.text if _edge_badge != null and _edge_badge.visible else ""


func _on_mute_toggled(state: bool) -> void:
	emit_signal("mute_toggled", state)


# --- M2 intervention ---------------------------------------------------------

## The headset holds only a device key, never the human's. A decision made here
## is a request: the server asks the human's own remote signer (NIP-46, paired
## from the web control centre) to sign the kind-31403, the human approves it
## there, and only that signed event is attributed and applied. Shown on the
## panel before the operator decides.
const HEADSET_DECISION_NOTICE: String = "Decisions made here are signed by your own signer: approve each one there. Your key never reaches this headset."

## Seconds between polls of a decision awaiting the human's signer.
const SIGNER_POLL_SECONDS: float = 2.0


## Wire the decide path. `http_base` is the visionclaw-server origin (scheme +
## host + port, no trailing slash); `nostr_auth` is the Rust NostrAuth that mints
## the NIP-98 header.
func configure_intervention(http_base: String, nostr_auth: RefCounted) -> void:
	_http_base = http_base.rstrip("/")
	_nostr_auth = nostr_auth


## Show the intervention panel for a broker case awaiting the operator's approval.
func show_case(case_id: String, summary: String) -> void:
	# A first press answers what was on the panel then, nothing shown since.
	if case_id != _current_case_id or (case_summary != null and case_summary.text != summary):
		_disarm_confirmation()
		_card_shown_ms = Time.get_ticks_msec()
	if case_id != _current_case_id:
		_close_reasoning_keyboard()
		set_decision_reasoning("")  # it was written about the other case
	_current_case_id = case_id
	if case_title != null:
		case_title.text = "Awaiting approval — %s" % case_id
	if case_summary != null:
		case_summary.text = summary
	if attribution_notice != null:
		attribution_notice.text = HEADSET_DECISION_NOTICE
		attribution_notice.visible = true
	if intervention_panel != null:
		intervention_panel.visible = true
	_refresh_overlay_shield()


func clear_case() -> void:
	_disarm_confirmation()
	_current_case_id = ""
	_close_reasoning_keyboard()
	if intervention_panel != null:
		intervention_panel.visible = false
	_refresh_overlay_shield()


## Ambient ACSP indicator: the count of open broker cases.
func set_case_count(count: int) -> void:
	_open_case_count = maxi(count, 0)
	if acsp_label != null:
		acsp_label.text = "ACSP: %d open" % _open_case_count


## Drive the gaze-dwell charging reticle (Rust SelectionArbiterNode.charge_ratio).
func set_dwell_charge(ratio: float) -> void:
	if dwell_reticle != null and dwell_reticle.has_method("set_charge"):
		dwell_reticle.set_charge(ratio)


func _on_approve_pressed() -> void:
	_press_decision("approve")


func _on_deny_pressed() -> void:
	_press_decision("reject")


# The first press of a decision button arms it; the second, on the same button
# and for the same case, submits.
func _press_decision(outcome: String) -> void:
	if Time.get_ticks_msec() - _card_shown_ms < CARD_SETTLE_MS:
		return
	var why: String = str(decision_blocked.call()) if decision_blocked.is_valid() else ""
	if why != "":
		_disarm_confirmation()
		flash_notice(why, 4.0)
		return
	if _confirm_outcome == outcome:
		if Time.get_ticks_msec() - _confirm_armed_ms < CONFIRM_MIN_GAP_MS:
			_confirm_armed_ms = Time.get_ticks_msec()
			return
		_disarm_confirmation()
		_submit_decision(outcome)
		return
	_disarm_confirmation()
	if _current_case_id.is_empty():
		return
	_confirm_outcome = outcome
	_confirm_armed_ms = Time.get_ticks_msec()
	_refresh_decision_buttons()
	_confirm_timer.start(CONFIRM_SECONDS)


func _disarm_confirmation() -> void:
	if _confirm_timer != null:
		_confirm_timer.stop()
	_confirm_outcome = ""
	_refresh_decision_buttons()


func _refresh_decision_buttons() -> void:
	if approve_button != null:
		approve_button.text = "Press again to approve" if _confirm_outcome == "approve" else "Approve"
	if deny_button != null:
		deny_button.text = "Press again to deny" if _confirm_outcome == "reject" else "Deny"


## Decide the selected case at once, for a caller that has asked already.
func approve_selected_case() -> void:
	_submit_decision("approve")


func deny_selected_case() -> void:
	_submit_decision("reject")


## The human's own reasoning for the next decision, typed or dictated. Sent
## verbatim; the headset never writes one of its own.
func set_decision_reasoning(text: String) -> void:
	_decision_reasoning = text
	_refresh_reasoning_label()


# The reasoning line and "Add reasoning" button sit above Approve / Deny, and the
# on-screen keyboard (the Memory Search model, onscreen_keyboard.gd) takes the
# panel's place while the human types. Built in code beside the scene's nodes;
# every key fires on press (Invariant 4). Whether a case needs a written
# rationale is the server's rule (rationale_required): nothing here decides it.
func _build_reasoning_ui() -> void:
	var ivbox: VBoxContainer = approve_button.get_parent().get_parent() as VBoxContainer
	var buttons_row: Node = approve_button.get_parent()
	_panel_anchor_top = intervention_panel.anchor_top
	# The rows need more height than the panel's slot. Grow upwards: growing down put
	# Approve and Deny below the edge of the HUD, out of the ray's reach.
	intervention_panel.grow_vertical = Control.GROW_DIRECTION_BEGIN
	_reasoning_label = _mk_label("", "The reasoning sent with your decision")
	_reasoning_label.name = "ReasoningLabel"
	_reasoning_label.autowrap_mode = TextServer.AUTOWRAP_WORD
	ivbox.add_child(_reasoning_label)
	ivbox.move_child(_reasoning_label, buttons_row.get_index())
	_reasoning_type_button = _press_fire(Button.new()) as Button
	_reasoning_type_button.name = "ReasoningTypeButton"
	_reasoning_type_button.text = "Add reasoning…"
	_reasoning_type_button.custom_minimum_size = Vector2(0, BTN_H)
	_reasoning_type_button.set_meta(HINT_META, "Open the keyboard and type your own reasoning for this decision")
	_reasoning_type_button.pressed.connect(open_reasoning_keyboard)
	ivbox.add_child(_reasoning_type_button)
	ivbox.move_child(_reasoning_type_button, buttons_row.get_index())
	_reasoning_keyboard_box = VBoxContainer.new()
	_reasoning_keyboard_box.name = "ReasoningKeyboard"
	_reasoning_keyboard_box.add_theme_constant_override("separation", 6)
	_reasoning_keyboard_box.visible = false
	_reasoning_keyboard_entry = _mk_label("", "The reasoning you are typing")
	_reasoning_keyboard_entry.name = "ReasoningKeyboardEntry"
	_reasoning_keyboard_entry.custom_minimum_size = Vector2(0, BTN_H)
	_reasoning_keyboard_entry.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	_reasoning_keyboard_entry.autowrap_mode = TextServer.AUTOWRAP_OFF
	_reasoning_keyboard_entry.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_reasoning_keyboard_entry.clip_text = true
	_reasoning_keyboard_box.add_child(_reasoning_keyboard_entry)
	var keys := _grid(10)
	keys.name = "ReasoningKeyboardKeys"
	keys.add_theme_constant_override("h_separation", 6)
	keys.add_theme_constant_override("v_separation", 6)
	for c: String in OnscreenKeyboard.character_keys():
		keys.add_child(_reasoning_key(c, c.to_upper() if c.length() == 1 else c, "Type “%s”" % c, 1.0))
	_reasoning_keyboard_box.add_child(keys)
	var bottom := HBoxContainer.new()
	bottom.name = "ReasoningKeyboardControls"
	bottom.add_theme_constant_override("separation", 6)
	bottom.add_child(_reasoning_key(OnscreenKeyboard.CANCEL, "Cancel", "Close the keyboard and keep the reasoning as it was", 1.2))
	bottom.add_child(_reasoning_key(OnscreenKeyboard.SPACE, "Space", "Type a space", 2.2))
	bottom.add_child(_reasoning_key(OnscreenKeyboard.BACKSPACE, "Delete", "Delete the last character", 1.2))
	bottom.add_child(_reasoning_key(OnscreenKeyboard.ENTER, "Done →", "Keep what you typed as your reasoning", 1.6))
	_reasoning_keyboard_box.add_child(bottom)
	ivbox.add_child(_reasoning_keyboard_box)
	_refresh_reasoning_label()
	_refresh_reasoning_entry()


func _reasoning_key(key: String, label: String, hint: String, stretch: float) -> Button:
	var b := _press_fire(Button.new()) as Button
	b.name = "ReasoningKey_%s" % key
	b.text = label
	b.custom_minimum_size = Vector2(0, BTN_H)
	b.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	b.size_flags_stretch_ratio = stretch
	b.focus_mode = Control.FOCUS_NONE
	b.set_meta(HINT_META, hint)
	b.pressed.connect(_on_reasoning_key.bind(key))
	return b


## Open the keyboard in the intervention panel, starting from the reasoning
## already set. The panel grows to the top of the HUD while the keys are up.
func open_reasoning_keyboard() -> void:
	if _reasoning_keyboard_box == null or _current_case_id.is_empty():
		return
	_disarm_confirmation()
	_reasoning_keyboard.text = _decision_reasoning.substr(0, OnscreenKeyboard.MAX_CHARS)
	_set_reasoning_typing(true)
	_refresh_reasoning_entry()


func _close_reasoning_keyboard() -> void:
	if _reasoning_keyboard_box == null:
		return
	_set_reasoning_typing(false)
	_card_shown_ms = Time.get_ticks_msec()  # Approve and Deny come back where the keys were


func _set_reasoning_typing(typing: bool) -> void:
	_reasoning_typing = typing
	_reasoning_keyboard_box.visible = typing
	for n: Control in [case_summary, attribution_notice, approve_button.get_parent(), _reasoning_label, _reasoning_type_button]:
		n.visible = not typing
	intervention_panel.anchor_top = 0.04 if typing else _panel_anchor_top


## One key press. Enter keeps the text as the decision reasoning (the same
## path as set_decision_reasoning) and closes the keyboard; Cancel closes it
## and leaves the reasoning as it was.
func _on_reasoning_key(key: String) -> void:
	var r: Dictionary = _reasoning_keyboard.press(key)
	match str(r["event"]):
		"submit":
			set_decision_reasoning(str(r["text"]))
			_close_reasoning_keyboard()
		"cancel":
			_close_reasoning_keyboard()
		_:
			_refresh_reasoning_entry()


func _refresh_reasoning_entry() -> void:
	if _reasoning_keyboard_entry == null:
		return
	var t: String = _reasoning_keyboard.text
	_reasoning_keyboard_entry.text = ("%s|" % t) if not t.is_empty() else "| type your reasoning…"
	_reasoning_keyboard_entry.add_theme_color_override("font_color", XRTheme.TEXT if not t.is_empty() else IDLE)


func _refresh_reasoning_label() -> void:
	if _reasoning_label == null:
		return
	_reasoning_label.text = ("Your reasoning: %s" % _decision_reasoning) if not _decision_reasoning.is_empty() \
		else "No reasoning set. Some cases need your own written rationale."


## The decision intent the headset sends: the action and the human's own
## reasoning. It claims no identity: the server finds the human's signer by
## this headset's device key, and attributes only what that signer signs.
func signer_decision_body(action: String, reasoning: String) -> Dictionary:
	return {"action": action, "reasoning": reasoning}


## Pairing needs proof that this headset holds its device key: the server
## issues a one-time code only to a request this headset signs (NIP-98), and
## the human types the code into the control centre's pairing form.
var _pair_code_http: HTTPRequest = null


## Ask the server for a pairing code with a request signed by the device key.
func request_pairing_code() -> void:
	if _nostr_auth == null or _http_base.is_empty() or _pair_code_http == null:
		return
	var url := "%s/api/broker/headset-signer/device-codes" % _http_base
	var auth: String = _nostr_auth.nip98_header(url, "POST")
	var err := _pair_code_http.request(url, PackedStringArray([
		"Authorization: %s" % auth,
		"Content-Type: application/json",
	]), HTTPClient.METHOD_POST, "{}")
	if err != OK:
		push_warning("HUD: pairing code request failed to start (%d)" % err)


## What to show for a pairing code answer.
func pairing_code_notice(response_code: int, body_text: String) -> String:
	var parsed: Variant = JSON.parse_string(body_text) if not body_text.is_empty() else null
	var body: Dictionary = parsed if parsed is Dictionary else {}
	var code := str(body.get("device_code", ""))
	if response_code < 200 or response_code >= 300 or code.is_empty():
		return "Could not get a pairing code (HTTP %d)." % response_code
	return "Pair this headset in the web control centre: device key %s, code %s-%s (valid %d minutes)." % [
		_device_key(), code.substr(0, 4), code.substr(4), int(float(body.get("expires_in_secs", 300)) / 60.0)]


func _on_pairing_code_completed(
	result: int,
	response_code: int,
	_headers: PackedStringArray,
	body: PackedByteArray
) -> void:
	if result != HTTPRequest.RESULT_SUCCESS:
		flash_notice("The server could not be reached for a pairing code.", 6.0)
		return
	flash_notice(pairing_code_notice(response_code, body.get_string_from_utf8()), 30.0)


## This headset's device key (hex), which the human binds in the control centre.
func _device_key() -> String:
	if _nostr_auth == null:
		return ""
	return str(_nostr_auth.pubkey_hex())


## Whether a server answer ends a headset decision (anything but awaiting).
func signer_state_is_final(response_code: int, body_text: String) -> bool:
	if response_code < 200 or response_code >= 300:
		return true
	var parsed: Variant = JSON.parse_string(body_text) if not body_text.is_empty() else null
	var body: Dictionary = parsed if parsed is Dictionary else {}
	return str(body.get("state", "")) != "awaiting_signer"


## What to tell the operator, from the intent's answer or a state poll.
func signer_state_notice(response_code: int, body_text: String) -> String:
	var parsed: Variant = JSON.parse_string(body_text) if not body_text.is_empty() else null
	var body: Dictionary = parsed if parsed is Dictionary else {}
	var code := str(body.get("code", ""))
	if response_code < 200 or response_code >= 300:
		if code == "device_not_paired":
			return "This headset is not paired with your signer. Pair it from the web control centre with device key %s." % _device_key()
		if code == "rationale_required":
			return "This case needs your own written rationale before your signer is asked."
		return "Decision refused by the server (HTTP %d)." % response_code
	match str(body.get("state", "")):
		"awaiting_signer":
			return "Awaiting your signer: approve the decision there."
		"applied":
			if not bool(body.get("attributed", false)):
				return "Signed, but recorded unattributed: not applied."
			if str(body.get("approver_label", "")) == "custodial":
				return "Signed with a custodial (agent-held) key and applied."
			return "Signed by you and applied."
		"refused":
			return "Refused: %s" % str(body.get("error", code))
		"timed_out":
			return "Your signer did not answer in time. The case stays open."
	return "Unexpected answer from the server (HTTP %d)." % response_code


# POST the decision intent (power-user-gated, NIP-98 with the device key). The
# server answers 202 while it asks the human's signer; the HUD then polls the
# request until it is applied, refused or timed out. The intent is emitted
# immediately so the loop is observable before the round-trip resolves.
func _submit_decision(outcome: String) -> void:
	if _current_case_id.is_empty():
		push_warning("HUD: no case selected for decision")
		return
	if not _pending_case_id.is_empty():
		push_warning("HUD: a decision is already in flight; ignoring new submission")
		return
	var case_id := _current_case_id
	if not _caps.is_empty() and not BackendCaps.supports(_caps, BackendCaps.INTERVENTION):
		flash_notice(BackendCaps.UNSUPPORTED_HINT, 4.0)
		return
	emit_signal("decision_submitted", case_id, outcome)
	if _nostr_auth == null or _http_base.is_empty() or decide_http == null:
		push_warning("HUD: intervention not configured; decision not dispatched")
		return
	var url := "%s/api/broker/cases/%s/signer-decisions" % [_http_base, case_id]
	var auth: String = _nostr_auth.nip98_header(url, "POST")
	var body := signer_decision_body(outcome, _decision_reasoning)
	var headers := PackedStringArray([
		"Authorization: %s" % auth,
		"Content-Type: application/json",
	])
	var err := decide_http.request(url, headers, HTTPClient.METHOD_POST, JSON.stringify(body))
	if err != OK:
		push_warning("HUD: decide request failed to start (%d)" % err)
		return
	_last_outcome = outcome
	_pending_case_id = case_id
	_signer_request_id = ""


# GET the state of the decision awaiting the human's signer.
func _poll_signer_request() -> void:
	if _signer_request_id.is_empty() or _nostr_auth == null or decide_http == null:
		return
	var url := "%s/api/broker/signer-decisions/%s" % [_http_base, _signer_request_id]
	var auth: String = _nostr_auth.nip98_header(url, "GET")
	var err := decide_http.request(url, PackedStringArray(["Authorization: %s" % auth]), HTTPClient.METHOD_GET)
	if err != OK:
		push_warning("HUD: signer state poll failed to start (%d)" % err)
		_finish_signer_decision(false)


func _finish_signer_decision(applied: bool) -> void:
	var decided_case := _pending_case_id
	_pending_case_id = ""
	_signer_request_id = ""
	_decision_reasoning = ""
	_refresh_reasoning_label()
	emit_signal("case_decided", decided_case, _last_outcome, applied)
	if applied and _current_case_id == decided_case:
		clear_case()


func _on_decide_completed(
	result: int,
	response_code: int,
	_headers: PackedStringArray,
	body: PackedByteArray
) -> void:
	if result != HTTPRequest.RESULT_SUCCESS:
		push_warning("HUD: decide failed for %s (result=%d)" % [_pending_case_id, result])
		flash_notice("The server could not be reached. The case stays open.", 6.0)
		_finish_signer_decision(false)
		return
	var text := body.get_string_from_utf8()
	flash_notice(signer_state_notice(response_code, text), 6.0)
	if response_code == 403 and text.contains("device_not_paired"):
		# Not paired yet: fetch a pairing code for the human to type in.
		request_pairing_code()
	if not signer_state_is_final(response_code, text):
		if _signer_request_id.is_empty():
			var parsed: Variant = JSON.parse_string(text)
			if parsed is Dictionary:
				_signer_request_id = str(parsed.get("request_id", ""))
		if _signer_request_id.is_empty():
			_finish_signer_decision(false)
			return
		get_tree().create_timer(SIGNER_POLL_SECONDS).timeout.connect(_poll_signer_request)
		return
	var parsed_final: Variant = JSON.parse_string(text) if not text.is_empty() else null
	var final: Dictionary = parsed_final if parsed_final is Dictionary else {}
	var applied := response_code >= 200 and response_code < 300 \
		and str(final.get("state", "")) == "applied" and bool(final.get("attributed", false))
	if not applied:
		push_warning("HUD: decision for %s not applied (code=%d)" % [_pending_case_id, response_code])
	_finish_signer_decision(applied)


## Beat readout from beat_pulse.gd (~4 Hz). `mic_on` is the real capture state
## (a refused permission leaves it off), so the toggle never claims to listen
## when it is not; the header badge shows whenever it is.
func set_beat_status(line: String, mic_on: bool, mic_state: String = "off") -> void:
	if _beat_label != null and _beat_label.text != line:
		_beat_label.text = line
	if mic_on != _beat_mic_on and _beat_mic_button != null:
		_style_toggle(_beat_mic_button, "Mic", mic_on)
	_beat_mic_on = mic_on
	_beat_badge = "● MIC" if mic_state == "off" or mic_state.is_empty() else "● MIC %s" % mic_state
	_refresh_mic_badge()


## Reflect the agent-offset switch on its button face (on = glide toward work target).
func set_agent_offsets_state(on: bool) -> void:
	if _agent_offsets_button != null:
		_agent_offsets_button.text = "Agent Offsets: On" if on else "Agent Offsets: Off"
		_agent_offsets_button.add_theme_color_override("font_color", ACCENT if on else IDLE)


func set_demo_active(active: bool) -> void:
	if _demo_button != null:
		_demo_button.text = "Stop Agent Demo" if active else "Start Agent Demo"
		_demo_button.add_theme_color_override("font_color", ACCENT if active else IDLE)


func set_visual_comfort(reduced_motion: bool, low_cost: bool) -> void:
	if _motion_toggle != null:
		_motion_toggle.set_pressed_no_signal(reduced_motion)
	if _quality_toggle != null:
		_quality_toggle.set_pressed_no_signal(low_cost)
