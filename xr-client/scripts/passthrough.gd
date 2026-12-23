extends Node

## The room behind the graph (ADR-2246). Off by default; offered only where the runtime
## reports an alpha blend mode, which a Quest does once the OpenXR Vendors plugin is in the
## project, and SteamVR on a Vive never does. Where it is not offered nothing here changes
## anything.
##
## The room is dimmed: labels and links are drawn for a dark ground, and a white wall would
## swallow them.

const DIM: float = 0.55

var on: bool = false
var _scene: Node = null
var _env: Environment = null
var _before: Dictionary = {}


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
		_env.background_color = Color(0.0, 0.0, 0.0, DIM)
		get_viewport().transparent_bg = true
	else:
		_env.background_mode = _before["mode"]
		_env.background_color = _before["colour"]
		get_viewport().transparent_bg = _before["clear"]
	# The floor drawn 200 m wide would cover the real one.
	if space != null and space.has_method("set_floor_hidden"):
		space.set_floor_hidden(want)
