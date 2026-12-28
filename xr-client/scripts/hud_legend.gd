extends RefCounted

## The legend (Show › Legend). Every swatch repeats the constant that paints the scene, so this is
## the live palette and no decoration; each names where it comes from. Rust tests
## (domain_palette_parity.rs) read the tables here and fail when they drift.

const HINT_META: StringName = &"hint"
const REGION_H: int = 524
const XRTheme := preload("res://scripts/xr_theme.gd")

const AgentRole := preload("res://scripts/agent_role.gd")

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

# --- Colour key ----------------------------------------------------
# Every swatch mirrors the constant that actually paints the scene, so the key
# is a legend of the live palette rather than a decorative one. Keep each entry
# in lockstep with its cited source; agent status rows reuse SWARM_STATUS_COLORS.
const GOLDEN_RATIO_CONJ: float = 0.61803398875               # render_store::community_color / query_var_color hue walk
const KEY_ANOMALY: Color = Color(1.0, 0.15, 0.1)             # render_store::community_color warn blend
const KEY_EDGE_FLOW: Color = Color(1.0, 0.80, 0.36)          # materials/edge_flow_common.gdshaderinc flow_color
const KEY_EDGE_SUBCLASS: Color = Color(0.62, 0.50, 1.0)      # materials/edge_flow_common.gdshaderinc subclass_color
const KEY_EDGE_INFERRED: Color = Color(1.0, 0.66, 0.12)      # materials/edge_flow_common.gdshaderinc inferred_color
const KEY_RAY_IDLE: Color = Color(0.35, 0.7, 1.0)            # graph_scene.gd RAY_IDLE_COLOR
const KEY_RAY_ACTIVE: Color = Color(0.3, 1.0, 0.4)           # graph_scene.gd RAY_ACTIVE_COLOR
const KEY_PANEL_HOVER: Color = Color(0.4, 0.9, 0.94)         # spatial_environment.gd HOVER_COLOR
const KEY_PANEL_GRAB: Color = Color(1.0, 0.72, 0.32)         # spatial_environment.gd GRAB_COLOR
const KEY_AVATAR_IDLE: Color = Color(0.50, 0.58, 0.68)        # agent_avatar.gd COLOR_IDLE
const KEY_BADGE: Color = Color(0.9, 0.95, 1.0)              # agent_avatar.gd COLOR_WORK_BADGE
const KEY_AVATAR_AWAITING: Color = Color(1.0, 0.62, 0.12)    # agent_avatar.gd COLOR_AWAITING
const KEY_AVATAR_SPEAKING: Color = Color(0.7, 0.85, 1.0)     # agent_avatar.gd COLOR_SPEAKING
# Role accents, from agent_role.gd itself (silhouette + 2-letter badge also differ).
const KEY_ROLE_COLORS: Array[Color] = [
	AgentRole.ROLES["architect"]["color"], AgentRole.ROLES["analyst"]["color"], AgentRole.ROLES["coder"]["color"],
	AgentRole.ROLES["reviewer"]["color"], AgentRole.ROLES["tester"]["color"], AgentRole.ROLES["optimizer"]["color"],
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


# The key's content, grouped. Each row: [Array[Color] swatches, label, hover hint].
static func sections() -> Array:
	return [
		{"title": "Nodes — coloured by domain (at first)", "rows": _domain_key_rows()},
		{"title": "Nodes", "rows": [
			[[community_swatch(1), community_swatch(2), community_swatch(3), community_swatch(4)],
				"Community hue", "Colour: Community — each node takes a golden-ratio hue keyed by its community"],
			[[KEY_NO_COMMUNITY], "No community", "Colour: Community — a grey node is in no community"],
			[KEY_HULL_SWATCHES, "Cluster hulls", "Hulls: translucent shell around each server cluster (largest 32, at least 4 members)"],
			[[KEY_ANOMALY], "Anomaly (blends to red)", "Anomalous nodes blend toward warning red; brighter rim = higher centrality"],
			[[query_swatch(0), query_swatch(1), query_swatch(2), query_swatch(3)],
				"Query mark ?v1…?v8", "Nodes marked as query variables take a saturated palette colour and a rim flag"],
		]},
		{"title": "Agents — node halo", "rows": [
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
			[KEY_ROLE_COLORS, "Roles AR AN CO RE TE OP", "In this order: cyan cage, amber ring, blue chevrons, magenta diamond, green fins, orange hoops"],
			[[KEY_BADGE], "Name +2", "Two more agents there, whose names have no room — look or point at one to read it"],
		]},
	]


## Key rows for the domain palette: one per canonical domain plus the fallback.
static func _domain_key_rows() -> Array:
	var rows: Array = []
	for r: Array in KEY_DOMAIN_SWATCHES:
		rows.append([[r[2]], String(r[1]), "Domain %s. The better connected, the lighter" % String(r[0])])
	rows.append([[KEY_DOMAIN_FALLBACK], "Other / none", "Nodes with no or an unrecognised domain"])
	return rows


## Sample community colour for community `k` (k ≥ 1). Mirrors
## render_store::community_color (no anomaly).
static func community_swatch(k: int) -> Color:
	return Color.from_hsv(fmod(float(k) * GOLDEN_RATIO_CONJ, 1.0), 0.6, 0.95)


## Query-variable overlay colour for palette `slot`. Mirrors render_store::query_var_color.
static func query_swatch(slot: int) -> Color:
	return Color.from_hsv(fmod(float(slot % 8) * GOLDEN_RATIO_CONJ, 1.0), 0.85, 1.0)


# One key row: swatches then a label. Carries KEY_META (the label) and a hover hint.
static func _key_row(colors: Array, label: String, hint: String) -> HBoxContainer:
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


static func build(w: RefCounted) -> Control:
	var p: VBoxContainer = w.page()
	var region: Array = w.scroll_list(REGION_H)
	var list: VBoxContainer = region[1]
	for sec: Dictionary in sections():
		list.add_child(w.header(str(sec["title"])))
		var grid: GridContainer = w.grid(2)
		for r: Array in sec["rows"]:
			grid.add_child(_key_row(r[0], r[1], r[2]))
		list.add_child(grid)
	p.add_child(region[0])
	return p
