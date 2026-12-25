extends RefCounted

## Darkens the edge of the view while the wearer flies faster than in the smallest room
## (ADR-2271). What rushes past at the edge, the floor above all, is what makes people unwell;
## it is there only as much as the flight is faster, and gone when that ends.

const TUNNEL_SHADER := preload("res://materials/travel_tunnel.gdshader")
const AWAY_M := 0.19          # just before the quad that dims the view (space_portals.gd)
const STRONGEST := 0.92
## Seconds for all of it to come or go: a sudden edge is itself disturbing.
const EASE_SEC := 0.25

var quad: MeshInstance3D = null
var strength: float = 0.0


## One frame at `speed`, where `slow` needs none of it and `fast` all.
func step(camera: Node3D, speed: float, slow: float, fast: float, delta: float) -> void:
	var want: float = STRONGEST * clampf(inverse_lerp(slow, fast, speed), 0.0, 1.0) if fast > slow else 0.0
	strength = move_toward(strength, want, delta * STRONGEST / EASE_SEC)
	if quad == null and strength > 0.0:
		_build(camera)
	if quad != null:
		quad.visible = strength > 0.0
		(quad.material_override as ShaderMaterial).set_shader_parameter("strength", strength)


func _build(camera: Node3D) -> void:
	var mat := ShaderMaterial.new()
	mat.shader = TUNNEL_SHADER
	mat.render_priority = 126
	quad = MeshInstance3D.new()
	quad.name = "TravelTunnel"
	quad.mesh = QuadMesh.new()
	(quad.mesh as QuadMesh).size = Vector2(3.0, 3.0)
	quad.material_override = mat
	quad.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	quad.position = Vector3(0.0, 0.0, -AWAY_M)
	camera.add_child(quad)
