extends Node

## The room behind the graph (ADR-2246). Off by default; offered only where the runtime
## reports an alpha blend mode, which a Quest does once the OpenXR Vendors plugin is in the
## project, and SteamVR on a Vive never does. Where it is not offered nothing here changes
## anything.
##
## The room is dimmed: labels and links are drawn for a dark ground, and a white wall would
## swallow them.

const RoomSize := preload("res://scripts/room_size.gd")
const DIM: float = 0.5

var on: bool = false
var _scene: Node = null
var _env: Environment = null
var _before: Dictionary = {}
var _veil: MeshInstance3D = null
var _reach_m: float = RoomSize.VEIL_M


func setup(scene: Node) -> void:
	_scene = scene


## Whether this headset can show the room now.
func offered() -> bool:
	var xr := XRServer.find_interface("OpenXR")
	return xr != null and xr.is_initialized() and offers(xr.get_supported_environment_blend_modes())


static func offers(modes: Array) -> bool:
	return modes.has(XRInterface.XR_ENV_BLEND_MODE_ALPHA_BLEND)


## Shows or hides the room. Returns whether it is shown.
func set_on(want: bool) -> bool:
	if want == on or (want and not offered()):
		return on
	var xr := XRServer.find_interface("OpenXR")
	if xr != null and not xr.set_environment_blend_mode(
			XRInterface.XR_ENV_BLEND_MODE_ALPHA_BLEND if want else XRInterface.XR_ENV_BLEND_MODE_OPAQUE) and want:
		return on
	clear_scene(want)
	return on


## The scene's half: nothing drawn where there is nothing, and a veil over the room.
func clear_scene(want: bool) -> void:
	if want == on:
		return
	on = want
	var world := _scene.get_node_or_null("WorldEnvironment") as WorldEnvironment
	var space := _scene.get_node_or_null("SpatialEnvironment")
	if want:
		_env = world.environment
		_before = {"mode": _env.background_mode, "colour": _env.background_color, "clear": get_viewport().transparent_bg}
		_env.background_mode = Environment.BG_COLOR
		_env.background_color = Color(0.0, 0.0, 0.0, 0.0)
		get_viewport().transparent_bg = true
		if _veil == null:
			_build_veil()
	else:
		_env.background_mode = _before["mode"]
		_env.background_color = _before["colour"]
		get_viewport().transparent_bg = _before["clear"]
	if _veil != null:
		_veil.visible = want
	# The floor drawn 200 m wide would cover the real one.
	if space != null and space.has_method("set_over_room"):
		space.set_over_room(want)


## The veil goes `metres` out: beyond everything that is drawn, as it only fills what is empty.
func reach(metres: float) -> void:
	_reach_m = metres
	if _veil != null:
		_veil.scale = Vector3.ONE * metres


# A transparent viewport clears to nothing whatever the background's alpha, so the veil is a
# sphere round the head, drawn before all else that is transparent.
func _build_veil() -> void:
	var ball := SphereMesh.new()  # of 1 m: `reach` makes it as large as it must be
	ball.radius = 1.0
	ball.height = 2.0
	ball.radial_segments = 16
	ball.rings = 8
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	mat.cull_mode = BaseMaterial3D.CULL_FRONT
	mat.albedo_color = Color(0.0, 0.0, 0.0, DIM)
	mat.render_priority = Material.RENDER_PRIORITY_MIN
	ball.material = mat
	_veil = MeshInstance3D.new()
	_veil.name = "RoomVeil"
	_veil.mesh = ball
	_veil.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_scene.get_node("XROrigin3D/XRCamera3D").add_child(_veil)
	reach(_reach_m)
