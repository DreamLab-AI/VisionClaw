extends RefCounted
## Used via `const ConnectionVolumeSource := preload("res://scripts/connection_volume_source.gd")`
## rather than a class_name, so a headless run with a stale global class cache
## still resolves it (see backend_caps.gd).

## The real content source behind a SpatialVolume (XR phase-1 contract §3.3):
## one BackendConnection plus a class mask (E3 bindings: knowledge ←
## visionclaw/0b0001, ontology ← visionclaw/0b0010, codescape ← codescape/0b1000).
##
## It owns its own node, faded, halo, impostor, edge and ribbon
## MultiMeshInstance3Ds and mounts them under the volume's Content node, so the
## volume's fit transform applies to them and to nothing else. Positions are in
## graph units; the volume maps them to world.
##
## Duck-typed interface (§3.3): content_id, content_ids, content_aabb, mount,
## unmount, position_of. The scene also calls pack() once per frame for each
## visible volume; a hidden volume calls clear_instances() and does not pack.
##
## Packing uses the connection client's pack slot `slot` (render_store pack
## slots, ADR-2159 D4): two volumes fed by one connection keep separate pack
## plans, so neither invalidates the other's.

## How often the masked id list is re-read while a generation is live. Nodes
## arrive with position frames after the topology, so the list grows over the
## first frames of a generation; a generation change re-reads at once.
const ID_REFRESH_SEC := 0.25

## Floats per edge instance as the gdext packers write it: 12 of transform and 4 of custom.
const EDGE_STRIDE := 16

## MultiMesh roles this source draws, in draw order.
const ROLES: Array[String] = ["nodes", "faded", "halos", "impostors", "edges", "ribbons"]
const EDGE_ROLES: Array[String] = ["edges", "ribbons"]
## Node size range passed to the packer (graph_scene's 0.7 .. 1.9 centrality lerp).
const SIZE_LO := 0.7
const SIZE_HI := 1.9
## Base node radius: this share of the mean spacing of the drawn nodes in the box, in
## metres between the two limits. The upper limit is the old fixed 3 cm, so a sparse
## graph looks as it did; a dense one gets nodes small enough to tell apart.
const NODE_RADIUS_SHARE := 0.13
const NODE_RADIUS_MIN_M := 0.004
const NODE_RADIUS_MAX_M := 0.03
## The radius follows its target only past this relative change: each step re-plans the
## pack, and nodes must not breathe as single nodes come and go.
const NODE_RADIUS_STEP := 0.1
const NodeLod := preload("res://scripts/node_lod.gd")
## Edge limit (sized from this volume's edge count, bounded by the triangle-budget
## ceiling) and the dropped-edge count: ADR-2188 D2.
const OverviewLod := preload("res://scripts/overview_lod.gd")

var conn: Node = null
var mask: int = 0
## Nodes excluded from content_aabb while grabbed (E7: a dragged outlier must
## not refit the volume under the hand). A set, because each hand may hold one
## (ADR-2172); the scene writes it from the held ids of this volume. Empty = none.
var grabbed_ids: PackedInt32Array = PackedInt32Array()
## Mounted container and its MultiMeshInstance3Ds by role; empty when unmounted.
var root: Node3D = null
var instances: Dictionary = {}
## The one box every layer of this graph is sorted and culled by, in the content's own units:
## the graph's, so that between graphs and beside a scanned scene the farther is drawn first
## (ADR-2170 decision 2), and within it the sorting offsets alone order the layers.
var sort_box: AABB = AABB()
## World metres a layer may reach past the outermost node's centre (a halo, a work beam).
const SORT_MARGIN_M := 0.5
## Render-store pack slot on the connection's client (unique per client).
var slot: int = 0
## World radius (metres) of a node of drawn scale 1, before the HUD size factor. The
## packer, the pick tests, the focus ring and the labels all read it.
var base_radius: float = NODE_RADIUS_MAX_M
var _base_radius_set: bool = false
## `base_radius` with the HUD size factor, as last packed.
var node_radius: float = NODE_RADIUS_MAX_M
## Instance counts from the last pack, by role.
var counts: Dictionary = {}
## Edges with both ends in this volume's class mask, before any limit (read with
## the pair list). `edge_total - drawn_edges()` is what the HUD reports as dropped.
var edge_total: int = 0
var edge_budget: int = OverviewLod.EDGE_DEFAULT

## role → MultiMeshInstance3D whose mesh and material this source copies
## (GraphScene's own NodesMulti, EdgesMulti, … at wiring time).
var _templates: Dictionary = {}
var _ids := PackedInt32Array()
var _ids_generation: int = -1
var _ids_read_ms: int = -1
var _pairs := PackedInt32Array()
var _pairs_generation: int = -1
var _pairs_read_ms: int = -1


func _init(connection: Node = null, class_mask: int = 0) -> void:
	conn = connection
	mask = class_mask
	# The mask is unique among the volumes one connection feeds, so it makes a
	# collision-free pack slot; slot 0 stays the default for other callers.
	slot = class_mask


## Pure: `0b0001`-style label for a 4-bit class mask.
static func mask_label(m: int) -> String:
	var bits: String = ""
	for b: int in range(3, -1, -1):
		bits += "1" if m & (1 << b) else "0"
	return "0b" + bits


func content_id() -> StringName:
	var cid: String = String(conn.conn_id) if conn != null else "none"
	return StringName("%s:%s" % [cid, mask_label(mask)])


## Use `templates[role]`'s mesh and material for that role. Call before mount.
func set_templates(templates: Dictionary) -> void:
	_templates = templates.duplicate()


## Pure: the base radius for `n` drawn nodes in a box of `size` metres.
static func radius_for(size: Vector3, n: int) -> float:
	var side: float = minf(size.x, minf(size.y, size.z))
	return clampf(NODE_RADIUS_SHARE * side * pow(maxf(float(n), 1.0), -1.0 / 3.0), NODE_RADIUS_MIN_M, NODE_RADIUS_MAX_M)


## Re-derive the radii for this frame. `size`: the box in world metres; `size_factor`:
## the HUD Node ± factor. Counts what the last pack drew, or every node before the first.
func update_node_radius(size: Vector3, size_factor: float) -> void:
	var drawn: int = int(demand()["nodes"])
	var n: int = drawn if drawn > 0 else content_ids().size()
	if n > 0:
		var want: float = radius_for(size, n)
		if not _base_radius_set or absf(want - base_radius) > base_radius * NODE_RADIUS_STEP:
			base_radius = want
			_base_radius_set = true
	node_radius = base_radius * size_factor


## World radius (metres) node `id` is drawn at.
func drawn_radius_of(id: int) -> float:
	var client: RefCounted = conn.client if conn != null else null
	if client == null or not client.has_method("drawn_scale_of"):
		return node_radius * SIZE_HI
	return node_radius * float(client.drawn_scale_of(id, SIZE_LO, SIZE_HI))


## Wire ids this volume draws, current generation.
func content_ids() -> PackedInt32Array:
	if conn == null:
		return PackedInt32Array()
	var now: int = Time.get_ticks_msec()
	var gen: int = int(conn.generation)
	if gen != _ids_generation or _ids_read_ms < 0 or now - _ids_read_ms >= int(ID_REFRESH_SEC * 1000.0):
		_ids = conn.node_ids_for_mask(mask)
		_ids_generation = gen
		_ids_read_ms = now
	return _ids


## Forget the cached id list (topology change, reconnect).
func invalidate() -> void:
	_base_radius_set = false
	_ids_read_ms = -1
	_ids_generation = -1
	_pairs_read_ms = -1
	_pairs_generation = -1


## This volume's own edges (both ends in the mask), heaviest first, re-read
## like content_ids(). An unchanged list keeps the edge pack plan valid.
func content_pairs() -> PackedInt32Array:
	if conn == null:
		return PackedInt32Array()
	var now: int = Time.get_ticks_msec()
	var gen: int = int(conn.generation)
	if gen != _pairs_generation or _pairs_read_ms < 0 or now - _pairs_read_ms >= int(ID_REFRESH_SEC * 1000.0):
		# Unknown total (-1): ask for the ceiling and count what came back.
		var total: int = int(conn.edge_count_for_mask(mask)) if conn.has_method("edge_count_for_mask") else -1
		var fresh: PackedInt32Array = conn.edges_for_mask(mask,
			OverviewLod.edge_draw_limit(total if total >= 0 else 0x7fffffff, edge_budget))
		edge_total = total if total >= 0 else fresh.size() / 2
		if fresh != _pairs:
			_pairs = fresh
		_pairs_generation = gen
		_pairs_read_ms = now
	return _pairs


## Pack this volume's instances for one frame. `cam_world`: the eye in world
## space. `node_ratio` / `edge_ratio`: world radius over mesh radius for a node
## and an edge (the HUD size factor folded in); the source divides by its own
## world-per-graph-unit scale. `gem_cap` / `cyl_cap`: this volume's share of the
## frame budget's near caps. `near_m` / `near_edge_m`: near-tier radii in metres.
func pack(cam_world: Vector3, node_ratio: float, edge_ratio: float, gem_cap: int, cyl_cap: int, near_m: float, near_edge_m: float) -> void:
	if root == null or conn == null or not root.is_inside_tree():
		return
	var client: RefCounted = conn.client
	if client == null or not client.has_method("build_node_buffer_lod"):
		return
	if client.has_method("set_pack_slot"):
		client.set_pack_slot(slot)
	var xf: Transform3D = root.global_transform
	var wpg: float = maxf(xf.basis.get_scale().x, 1.0e-9)
	var cam_g: Vector3 = xf.affine_inverse() * cam_world
	var nbuf: PackedFloat32Array = client.build_node_buffer_lod(content_ids(), node_ratio / wpg, SIZE_LO, SIZE_HI,
		cam_g, maxi(gem_cap, 0), near_m / wpg)
	counts["nodes"] = NodeLod.assign(instances["nodes"], nbuf)
	counts["impostors"] = NodeLod.assign(instances["impostors"], client.impostor_node_buffer())
	var fbuf: PackedFloat32Array = client.faded_node_buffer()
	counts["faded"] = NodeLod.assign(instances["faded"], fbuf)
	var tpl: Node = _templates.get("halos", null)
	var halos_off: bool = tpl != null and bool(tpl.get_meta(NodeLod.HALOS_OFF, false))
	(instances["halos"] as MultiMeshInstance3D).visible = not halos_off
	counts["halos"] = 0 if halos_off else NodeLod.assign_halo(instances["halos"], nbuf, fbuf)
	var ebuf: PackedFloat32Array = client.build_edge_buffer_lod(content_pairs(), edge_ratio / wpg, cam_g,
		maxi(cyl_cap, 0), near_edge_m / wpg)
	counts["edges"] = NodeLod.assign_stride(instances["edges"], ebuf, EDGE_STRIDE)
	counts["ribbons"] = NodeLod.assign_stride(instances["ribbons"], client.ribbon_edge_buffer(), EDGE_STRIDE)
	var e_mmi: MultiMeshInstance3D = instances["edges"]
	var r_mmi: MultiMeshInstance3D = instances["ribbons"]
	NodeLod.sync_edge_params(e_mmi.material_override, r_mmi.material_override)
	_share_sort_box(wpg)


## The box comes with the pack, a dragged node included, so that it is not culled with the layer.
## `content_aabb` would look every node up again in each frame.
func _share_sort_box(wpg: float) -> void:
	sort_box = conn.aabb_from_flat(conn.client.drawn_aabb()).grow(SORT_MARGIN_M / wpg)
	for role: String in instances:
		(instances[role] as MultiMeshInstance3D).custom_aabb = sort_box


func drawn_nodes() -> int:
	return int(counts.get("nodes", 0)) + int(counts.get("impostors", 0)) + int(counts.get("faded", 0))


## Edges this volume drew in the last pack (near cylinders + far ribbons).
func drawn_edges() -> int:
	return int(counts.get("edges", 0)) + int(counts.get("ribbons", 0))


## Edges this volume has but did not draw: the selected budget, or an end
## that is not drawn (folded away). Never clipped silently (ADR-2179 P4).
func dropped_edges() -> int:
	return OverviewLod.dropped(edge_total, drawn_edges())


## Empty every instance buffer (volume hidden or connection offline).
func clear_instances() -> void:
	for role: String in instances:
		var mmi: MultiMeshInstance3D = instances[role]
		if mmi != null and mmi.multimesh != null and mmi.multimesh.instance_count != 0:
			mmi.multimesh.instance_count = 0
	counts.clear()


## Drawn totals for the frame budget: {"nodes", "edges"} plus per-role counts.
func demand() -> Dictionary:
	return {
		"nodes": int(counts.get("nodes", 0)) + int(counts.get("impostors", 0)) + int(counts.get("faded", 0)),
		"edges": int(counts.get("edges", 0)) + int(counts.get("ribbons", 0)),
	}


## Full extent over content_ids() in graph units, excluding the grabbed nodes.
func content_aabb() -> AABB:
	if conn == null:
		return AABB()
	return conn.render_aabb_for_ids(content_ids(), grabbed_ids)


func position_of(id: int) -> Vector3:
	if conn == null:
		return Vector3.ZERO
	return conn.node_position(id)


func mount(parent: Node3D) -> void:
	unmount()
	if parent == null:
		return
	root = Node3D.new()
	root.name = "Source_%s" % String(content_id()).replace(":", "_")
	for role: String in ROLES:
		var mmi := _make_instance(role)
		root.add_child(mmi)
		instances[role] = mmi
	parent.add_child(root)


func unmount() -> void:
	if root == null:
		return
	if root.get_parent() != null:
		root.get_parent().remove_child(root)
	root.free()
	root = null
	instances.clear()
	counts.clear()
	if conn != null and conn.client != null and conn.client.has_method("drop_pack_slot"):
		conn.client.drop_pack_slot(slot)


func is_mounted() -> bool:
	return root != null


func instance(role: String) -> MultiMeshInstance3D:
	return instances.get(role, null)


func _make_instance(role: String) -> MultiMeshInstance3D:
	var mmi := MultiMeshInstance3D.new()
	mmi.name = role.capitalize().replace(" ", "")
	var mm := MultiMesh.new()
	mm.transform_format = MultiMesh.TRANSFORM_3D
	var is_edge: bool = EDGE_ROLES.has(role)
	mm.use_colors = not is_edge
	mm.use_custom_data = true
	var tpl: MultiMeshInstance3D = _templates.get(role, null)
	if tpl != null:
		if tpl.multimesh != null:
			mm.mesh = tpl.multimesh.mesh
			mm.use_colors = tpl.multimesh.use_colors
			mm.use_custom_data = tpl.multimesh.use_custom_data
		mmi.material_override = tpl.material_override
		mmi.cast_shadow = tpl.cast_shadow
		mmi.sorting_offset = tpl.sorting_offset
		mmi.layers = tpl.layers
	mm.instance_count = 0
	mmi.multimesh = mm
	return mmi
