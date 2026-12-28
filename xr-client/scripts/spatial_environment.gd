extends Node3D
const XrPrefs := preload("res://scripts/xr_prefs.gd")
## World-fixed spatial reference and a single pooled graph focus marker.
## Never reparents/moves the camera, never traverses the complete graph per frame.

const NodeLod := preload("res://scripts/node_lod.gd")

signal visual_comfort_changed(reduced_motion: bool, low_cost: bool)

const FOCUS_TIMEOUT_MSEC: int = 350
const FOCUS_WORLD_DIAMETER: float = 0.18
const HOVER_COLOR := Color(0.4, 0.9, 0.94, 0.88)
const GRAB_COLOR := Color(1.0, 0.72, 0.32, 0.95)

## The most of its brightness and its alpha a link loses as it breathes.
const BREATHE_DEPTH := 0.25

var _scene: Node3D
var _focus: MeshInstance3D
var _focus_material: ShaderMaterial
var _target_id: int = -1
var _last_target_msec: int = 0
var _reduced_motion: bool = true
var _low_cost: bool = false
var _over_room: bool = false
var _node_materials: Array[Material] = []
var _node_meshes: Array[MultiMeshInstance3D] = []
var _edge_material: ShaderMaterial
var _halo_mesh: MultiMeshInstance3D      # NodesHaloMulti (camera-facing halo quads)
var _halo_material: ShaderMaterial
var _eye_candy: Node3D                   # EyeCandy: the budgeted visual extras (eye_candy.gd)

const EyeCandy := preload("res://scripts/eye_candy.gd")

func _ready() -> void:
    add_to_group("xr_visual_environment")
    _scene = get_parent() as Node3D
    # Scene-local duplicates prevent comfort choices from mutating shared assets.
    for path: String in ["GraphRoot/NodesMulti", "GraphRoot/NodesFadedMulti"]:
        var mesh: MultiMeshInstance3D = _scene.get_node_or_null(path)
        if mesh != null and mesh.material_override != null:
            var material: Material = mesh.material_override.duplicate(true)
            mesh.material_override = material
            _node_meshes.append(mesh)
            _node_materials.append(material)
    _halo_mesh = _scene.get_node_or_null("GraphRoot/NodesHaloMulti")
    if _halo_mesh != null and _halo_mesh.material_override is ShaderMaterial:
        _halo_material = _halo_mesh.material_override.duplicate(true) as ShaderMaterial
        _halo_mesh.material_override = _halo_material
    var edge_mesh: MultiMeshInstance3D = _scene.get_node_or_null("GraphRoot/EdgesMulti")
    if edge_mesh != null and edge_mesh.material_override is ShaderMaterial:
        _edge_material = edge_mesh.material_override.duplicate(true) as ShaderMaterial
        edge_mesh.material_override = _edge_material
    var floor_mesh := PlaneMesh.new()
    floor_mesh.size = Vector2(200.0, 200.0)
    var floor_material := ShaderMaterial.new()
    floor_material.shader = preload("res://materials/spatial_floor.gdshader")
    var floor_instance := MeshInstance3D.new()
    floor_instance.name = "SpatialFloor"
    floor_instance.mesh = floor_mesh
    floor_instance.material_override = floor_material
    floor_instance.position.y = -0.02
    floor_instance.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
    add_child(floor_instance)

    _focus_material = ShaderMaterial.new()
    _focus_material.shader = preload("res://materials/focus_ring.gdshader")
    var quad := QuadMesh.new()
    quad.size = Vector2(FOCUS_WORLD_DIAMETER, FOCUS_WORLD_DIAMETER)
    _focus = MeshInstance3D.new()
    _focus.name = "GraphFocusRing"
    _focus.mesh = quad
    _focus.material_override = _focus_material
    _focus.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
    _focus.visible = false
    add_child(_focus)
    # The visual extras (sky, ribbon frames, motes) live under this node, so the
    # scene needs no extra wiring; set_visual_comfort below reaches them.
    _eye_candy = EyeCandy.new()
    add_child(_eye_candy)
    _eye_candy.setup(_scene)
    # An explicit environment value wins (a launch configuration); otherwise the
    # operator's stored HUD choice (xr_prefs.cfg, ADR-2189 audit finding 13); else
    # the comfort defaults (reduced motion on, full visuals; low-cost visuals on Android).
    var motion_value := OS.get_environment("XR_REDUCED_MOTION").to_lower().strip_edges()
    var reduced: bool = XrPrefs.get_flag(XrPrefs.KEY_REDUCED_MOTION, true)
    if not motion_value.is_empty():
        reduced = motion_value not in ["0", "false", "off"]
    var quality_value := OS.get_environment("XR_VISUAL_QUALITY").to_lower().strip_edges()
    # Off on a desktop; on where the headset does its own drawing, until measured there.
    var low_cost: bool = XrPrefs.get_flag(XrPrefs.KEY_LOW_COST, OS.has_feature("android"))
    if not quality_value.is_empty():
        low_cost = quality_value == "low"
    set_visual_comfort(reduced, low_cost)
    if _scene != null and _scene.has_signal("node_targeted_in_scene"):
        _scene.connect("node_targeted_in_scene", _on_node_targeted)
    _bind_hud.call_deferred()

func _on_node_targeted(node_id: int) -> void:
    _target_id = node_id
    _last_target_msec = Time.get_ticks_msec()

func _process(_delta: float) -> void:
    if _scene == null:
        return
    # Pure environment previews intentionally have no graph client.
    if not "_binary_client" in _scene:
        return
    var client: RefCounted = _scene.get("_binary_client") as RefCounted
    var graph_root: Node3D = _scene.get_node_or_null("GraphRoot")
    var camera := get_viewport().get_camera_3d()
    # Either hand may hold a node (ADR-2172); the marker follows the first held one,
    # in that node's own volume frame.
    var grabbed: int = int(_scene.call("_any_grab_id")) if _scene.has_method("_any_grab_id") else -1
    var active_id: int = grabbed if grabbed >= 0 else _target_id
    var recent: bool = grabbed >= 0 or Time.get_ticks_msec() - _last_target_msec < FOCUS_TIMEOUT_MSEC
    _focus.visible = client != null and graph_root != null and camera != null and active_id >= 0 and recent
    if not _focus.visible:
        return
    var position_in_graph: Vector3 = client.call("node_position", active_id)
    var frame: Transform3D = graph_root.global_transform
    if _scene.has_method("focus_frame_for"):
        frame = _scene.call("focus_frame_for", active_id)
    _focus.global_position = frame * position_in_graph
    # A world-space billboard remains at the target's actual depth in both eyes.
    _focus.global_basis = camera.global_basis
    # The largest node has 0.114 m diameter at the 3 cm base radius, inside this
    # 0.18 m marker; the scene scales it with the radius of the node's own volume.
    var size_factor: float = float(_scene.call("focus_ring_scale", active_id)) if _scene.has_method("focus_ring_scale") else 1.0
    _focus.scale = Vector3.ONE * size_factor
    _focus_material.set_shader_parameter("focus_color", GRAB_COLOR if grabbed >= 0 else HOVER_COLOR)


## Called by the operator HUD, or seeded from the environment at scene creation.
func set_visual_comfort(reduced_motion: bool, low_cost: bool) -> void:
    _reduced_motion = reduced_motion
    _low_cost = low_cost
    var floor_instance := get_node_or_null("SpatialFloor") as MeshInstance3D
    if floor_instance != null:
        floor_instance.visible = not low_cost and not _over_room
    # MSAA is desktop-only. Under the Compat renderer the OpenXR multiview
    # swapchain cannot be multisampled: enabling it leaves the eye framebuffers
    # incomplete (GL_INVALID_FRAMEBUFFER_OPERATION every frame) and the headset
    # renders black. Verified on VIVE Pro / SteamVR 2.16.7 with Godot 4.6.1 and
    # 4.7.2 (2026-09-08); XR_VISUAL_QUALITY=low was the workaround.
    var viewport := get_viewport()
    viewport.msaa_3d = Viewport.MSAA_DISABLED if low_cost or viewport.use_xr else Viewport.MSAA_2X
    for i: int in range(_node_meshes.size()):
        # Retain the original halo resource so toggling low-cost off is reversible.
        var base: Material = _node_materials[i]
        var material: Material = base.duplicate()
        var halo: ShaderMaterial = base.next_pass as ShaderMaterial
        if low_cost:
            material.next_pass = null
        elif halo != null:
            var local_halo := halo.duplicate() as ShaderMaterial
            local_halo.set_shader_parameter("query_pulse_depth", 0.0 if reduced_motion else 0.12)
            material.next_pass = local_halo
        _node_meshes[i].material_override = material
    # The node halo is its own quad layer (NodesHaloMulti): low cost hides it,
    # reduced motion stops the query-variable pulse.
    if _halo_mesh != null:
        _halo_mesh.visible = not low_cost
        # The scene's volumes draw layers of their own, copied from this one: they read it here.
        _halo_mesh.set_meta(NodeLod.HALOS_OFF, low_cost)
    if _halo_material != null:
        _halo_material.set_shader_parameter("query_pulse_depth", 0.0 if reduced_motion else 0.12)
    if _edge_material != null:
        _edge_material.set_shader_parameter("pulse_energy", 0.0 if reduced_motion or low_cost else 0.20)
        _apply_link_strength()
    # Every extra follows the same two switches: low cost turns them all off,
    # reduced motion keeps the motes still.
    if _eye_candy != null:
        _eye_candy.set_comfort(reduced_motion, low_cost)
    visual_comfort_changed.emit(reduced_motion, low_cost)
    var hud: Node = _scene.get_node_or_null("XROrigin3D/XRCamera3D/HUD")
    if hud == null:
        hud = _scene.get_node_or_null("XROrigin3D/HUD")
    if hud != null and hud.has_method("set_visual_comfort"):
        hud.call("set_visual_comfort", reduced_motion, low_cost)

## The visual-extras controller (tier, grant and cost introspection).
func get_eye_candy() -> Node3D:
    return _eye_candy

func get_visual_comfort() -> Dictionary:
    return {"reduced_motion": _reduced_motion, "low_cost": _low_cost}


func _bind_hud() -> void:
    var hud: Node = _scene.get_node_or_null("XROrigin3D/HUD")
    if hud == null:
        hud = _scene.get_node_or_null("XROrigin3D/XRCamera3D/HUD")
    if hud == null:
        return
    if hud.has_signal("control_pressed"):
        hud.connect("control_pressed", _on_visual_control)
    if hud.has_method("set_visual_comfort"):
        hud.call("set_visual_comfort", _reduced_motion, _low_cost)

## While the real room shows behind the graph (passthrough.gd): no drawn floor, and links
## strong enough for a lit wall behind them.
func set_over_room(on: bool) -> void:
    _over_room = on
    (get_node("SpatialFloor") as MeshInstance3D).visible = not _low_cost and not on
    _apply_link_strength()

# Links are faint by design against the dark sky; over a room they would be gone. They swell
# and fade a little together, never so far that one looks like it is not there.
func _apply_link_strength() -> void:
    if _edge_material == null:
        return
    var alpha: float = 0.09 if _low_cost else 0.16
    _edge_material.set_shader_parameter("base_alpha", 0.75 if _over_room else alpha)
    _edge_material.set_shader_parameter("breathe_depth", 0.0 if _reduced_motion else BREATHE_DEPTH)

func _on_visual_control(action: String) -> void:
    if action.begins_with("visual_motion:"):
        set_visual_comfort(action == "visual_motion:1", _low_cost)
        XrPrefs.set_flag(XrPrefs.KEY_REDUCED_MOTION, _reduced_motion)
    elif action.begins_with("visual_quality:"):
        set_visual_comfort(_reduced_motion, action == "visual_quality:1")
        XrPrefs.set_flag(XrPrefs.KEY_LOW_COST, _low_cost)
