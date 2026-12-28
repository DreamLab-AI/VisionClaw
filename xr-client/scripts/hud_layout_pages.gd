extends RefCounted

## Layout: how the graph is laid out, which the server does for everyone (ADR-2189 §2).

const XRTheme := preload("res://scripts/xr_theme.gd")
const Widgets := preload("res://scripts/hud_widgets.gd")
const StateButton := preload("res://scripts/hud_state_button.gd")
const BackendCaps := preload("res://scripts/backend_caps.gd")
const PhysicsFields := preload("res://scripts/physics_fields.gd")
const FORCE_ROWS := 4

var mode: StateButton = null
var spread_value: Label = null
var motion_value: Label = null
var fold_value: Label = null
var fold_plus: Button = null
var fold_minus: Button = null
var reset: Button = null
var physics: Label = null
var hierarchy: StateButton = null
var rest: StateButton = null
var shells: HBoxContainer = null
var shells_value: Label = null
var planes: StateButton = null
var gap_value: Label = null
var flat: StateButton = null
var force: StateButton = null
var force_title: Label = null
var force_rows: Array = []       # [{box, name, value, minus, plus}]

var _w: Widgets = null
var _scope: String = ""


func build(w: Widgets, scope_text: String) -> Dictionary:
	_w = w
	_scope = scope_text
	return {"arrange": _arrange(), "shape": _shape(), "forces": _forces()}


func _shared() -> Label:
	var l := _w.line("⚠ %s." % _scope, "The server keeps one layout, so what you change here changes for all who look at the graph", Widgets.SMALL)
	l.name = "SharedScope"
	l.add_theme_color_override("font_color", XRTheme.AMBER)
	return l


func _arrange() -> Control:
	var p := _w.page()
	p.add_child(_shared())
	mode = _w.state("Layout mode, for everyone", "layout_mode_cycle", "How the nodes are set out. Press for the next of six")
	p.add_child(mode)
	var spread := _w.stepper("SpreadRow", "spread", "Spread", "How far apart the nodes stand")
	spread_value = spread.get_node("Value")
	p.add_child(spread)
	var motion := _w.stepper("MotionRow", "motion", "Motion", "How lively the layout is: more moves faster and settles later")
	motion_value = motion.get_node("Value")
	p.add_child(motion)
	rest = _w.state("Rest when settled", "rest_toggle", "Stops calculating a settled layout, for everyone, until a node, a force or the graph changes. Saves power and heat")
	p.add_child(rest)
	var fold := _w.stepper("FoldRow", "fold", "Fold", "Gathers small groups into one node each: 0 shows all, 3 the least")
	fold_minus = fold.get_child(1)
	fold_value = fold.get_node("Value")
	fold_plus = fold.get_child(3)
	p.add_child(fold)
	reset = _w.button("Reset layout", "reset_layout", "Boxes back in their places, nodes set out anew, for everyone. Press twice", "Press again to reset it for everyone")
	reset.name = "ResetLayout"
	p.add_child(reset)
	physics = _w.line("", "Whether the server is still moving the nodes", Widgets.SMALL)
	p.add_child(physics)
	return p


func _shape() -> Control:
	var p := _w.page()
	p.add_child(_shared())
	hierarchy = _w.state(PhysicsFields.label("dagBiasK").get_slice(":", 0), "hierarchy_toggle", PhysicsFields.description("dagBiasK"))
	p.add_child(hierarchy)
	shells = _w.stepper("ShellsRow", "shells", PhysicsFields.label("dagLevelDistance"), PhysicsFields.description("dagLevelDistance"))
	shells_value = shells.get_node("Value")
	p.add_child(shells)
	planes = _w.state("Planes", "planes_toggle", "Sets each kind of node on a plane of its own")
	p.add_child(planes)
	var gap := _w.stepper("PlaneGapRow", "plane_gap", "Plane spacing", "How far apart the planes are")
	gap_value = gap.get_node("Value")
	p.add_child(gap)
	flat = _w.state("View", "flat_toggle", "The whole depth, or pressed flat")
	p.add_child(flat)
	var rings := _w.row("RingsRow")
	var called := _w.line("Rings, for everyone", "Sets the nodes on rings round the middle. Round one node: that node's own menu")
	called.size_flags_stretch_ratio = 1.9
	rings.add_child(called)
	for spec: Array in [["By depth", "radial_dag", "Rings by depth in the hierarchy"],
			["By kind", "radial_type", "A ring for each kind of node"], ["None", "radial_off", "Takes the rings away"]]:
		rings.add_child(_w.button(spec[0], spec[1], spec[2]))
	p.add_child(rings)
	set_states(false, false, false)
	return p


func _forces() -> Control:
	var p := _w.page()
	p.add_child(_shared())
	var sel := _w.row()
	sel.add_child(_w.button("←", "forces_prev", "The force before this one"))
	force_title = _w.line("…")
	force_title.name = "ForceTitle"
	force_title.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	force_title.size_flags_stretch_ratio = 4.0
	sel.add_child(force_title)
	sel.add_child(_w.button("→", "forces_next", "The next force"))
	p.add_child(sel)
	force = _w.state("This force, for everyone", "forces_toggle", "Switches this force on or off")
	p.add_child(force)
	for i: int in FORCE_ROWS:
		var r := _w.row()
		var name_l := _w.line("")
		var value := _w.label("", "", 24)
		value.custom_minimum_size.x = 120
		value.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		var minus := _w.button("−", "forces_step:%d:-1" % i, "Less")
		var plus := _w.button("+", "forces_step:%d:1" % i, "More")
		for b: Button in [minus, plus]:
			b.size_flags_horizontal = Control.SIZE_FILL
			b.custom_minimum_size.x = Widgets.BTN_H + 8
		for c: Control in [name_l, minus, value, plus]:
			r.add_child(c)
		r.visible = false
		p.add_child(r)
		force_rows.append({"box": r, "name": name_l, "value": value, "minus": minus, "plus": plus})
	return p


# --- what GraphScene and graph_parity.gd report -----------------------------------------

func set_mode(text: String) -> void:
	mode.show_value(text)


## The dial's place, 0 to 1; negative until the server has said its numbers.
func set_motion(at: float) -> void:
	motion_value.text = "…" if is_nan(at) else "%d%%" % roundi(at * 100.0)


## `by_mode`: the layout mode itself asks for the spheres, so the switch cannot take them away.
func set_states(hierarchy_on: bool, is_flat: bool, planes_on: bool, by_mode: bool = false) -> void:
	hierarchy.show_on(hierarchy_on or by_mode, "On, by the layout mode" if by_mode else "")
	planes.show_on(planes_on)
	flat.show_value("Flat" if is_flat else "3D")


## `note` says that the row does not act now; "" while it does. The row stays usable: its value is stored.
func _show_idle(row: Control, name_l: Label, text: String, note: String) -> void:
	name_l.text = text + note
	row.modulate.a = 1.0 if note == "" else 0.55


func set_values(spread: float, shells_apart: float, gap: float, physics_text: String, shells_act: bool = true) -> void:
	# The repulsion in force: some hundreds, or a ratio around 0.1 in LinLog mode.
	spread_value.text = "%d" % roundi(spread) if spread >= 10.0 else "%.2f" % spread
	shells_value.text = "%d" % roundi(shells_apart)
	_show_idle(shells, shells.get_child(0) as Label, PhysicsFields.label("dagLevelDistance"), "" if shells_act else "\nIdle while %s is off" % hierarchy.text)
	gap_value.text = "%d" % roundi(gap)
	physics.text = "" if physics_text == "" else "Physics: %s" % physics_text


func set_fold(level: int) -> void:
	fold_value.text = "%d" % level
	if _w.supports(BackendCaps.FOLD):
		fold_plus.disabled = level >= 3
		fold_minus.disabled = level <= 0


## `enabled` is null until the server's value is known. `rows` are [{label, value, hint}].
func show_force(group: String, index: int, total: int, enabled: Variant, rows: Array) -> void:
	force_title.text = "%s, for everyone  (%d of %d)" % [group, index + 1, total]
	if enabled == null:
		force.show_value("not read yet")
	else:
		force.show_on(bool(enabled))
	# One line for four idle rows: which switch they wait for is this one, right above them.
	for i: int in FORCE_ROWS:
		var r: Dictionary = force_rows[i]
		(r["box"] as Control).visible = i < rows.size()
		if i < rows.size():
			_show_idle(r["box"] as Control, r["name"] as Label, str(rows[i]["label"]),
				"  (idle)" if str(rows[i].get("idle", "")) != "" else "")
			(r["value"] as Label).text = str(rows[i]["value"])
			for part: String in ["name", "minus", "plus"]:
				(r[part] as Control).set_meta(Widgets.HINT_META, str(rows[i].get("hint", "")))
				(r[part] as Control).set_meta(Widgets.HINT_BASE_META, str(rows[i].get("hint", "")))
	_w.set_caps(_w._caps)
