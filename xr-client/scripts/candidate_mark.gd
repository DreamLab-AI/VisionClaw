extends MultiMeshInstance3D
## Used via `const CandidateMark := preload("res://scripts/candidate_mark.gd")`.
##
## Marks the nodes of the open question, or else of one that somebody shows the room (ADR-2282, points
## 5 and 7): a ring at each page, a row of dots with a gap and a "?" on a dark disc where something may
## be missing, such a "?" beside a recorded link in question. One draw call. It is no node and no link:
## nothing can point at it, count it or send it.
##
## Without an open question it does not run at all. With one it asks Rust once a frame, for all
## volumes together, whether a marked node moved (mark.rs), and takes the new buffer only then.

const ConnectionVolumeSource := preload("res://scripts/connection_volume_source.gd")
const VolumePicker := preload("res://scripts/volume_picker.gd")
## The pages are VisionClaw's; Codescape's files are none.
const CONN := &"visionclaw"
## Over the nodes' texts, also where a memory route has raised those (text_batch.gd PRIORITY_OVER_ROUTE,
## 11): under them the marks were lost in a graph full of titles. Under what is held and the panel.
## The desktop dims the rest of its view too. Here that would be a blend over both eyes' whole picture
## in every frame, so it is left out; the dark rims and the disc do that work where it is needed.
const PRIORITY: int = 12

## The desktop's green (questionMarkMaterial.ts), in which no link is drawn, with a dark rim. The shapes
## alone tell it from one: separate dots, a "?", and a ring in four pieces, as the room's are whole.
const INK := Color("1dffa2")
const RIM := Color("10141c")

const SHADER := """
shader_type spatial;
render_mode unshaded, blend_mix, depth_test_disabled, depth_draw_never, cull_disabled, shadows_disabled;

#include "res://materials/linear_colour.gdshaderinc"

uniform vec3 ink;
uniform vec3 rim;
// Half the thickness of the stroke and the width of the rim round it, as shares of the glyph.
const float STROKE = 0.09;
const float BOLD = 0.12;
const float EDGE = 0.10;
// Half the width of each of the ring's four breaks: with a rim on both sides something is left of it.
const float BREAK = 0.22;
// The size of a dot without its rim, and of the "?" on its disc.
const float DOT = 0.68;
const float SIGN = 0.66;
// Half the thickness of the line round the disc.
const float LINE = 0.035;

varying flat int shape;

void vertex() {
	shape = int(INSTANCE_CUSTOM.x + 0.5);
	// Turned to the eye; the instance gives its place and size.
	float size = length(MODEL_MATRIX[0].xyz);
	vec3 at = MODEL_MATRIX[3].xyz + (INV_VIEW_MATRIX[0].xyz * VERTEX.x + INV_VIEW_MATRIX[1].xyz * VERTEX.y) * size;
	POSITION = PROJECTION_MATRIX * (VIEW_MATRIX * vec4(at, 1.0));
	UV = VERTEX.xy;
}

// The distance to the line of a "?": three quarters of a circle, a stem, and a point under it.
float ask(vec2 p) {
	vec2 c = p - vec2(0.0, 0.38);
	float bow = (c.x < 0.0 && c.y < 0.0)
			? min(length(c - vec2(-0.36, 0.0)), length(c - vec2(0.0, -0.36)))
			: abs(length(c) - 0.36);
	float stem = length(p - vec2(0.0, clamp(p.y, -0.28, 0.02)));
	float point = length(p - vec2(0.0, -0.68)) - 0.04;
	return min(min(bow, stem), point) - BOLD;
}

void fragment() {
	float d = 1.0;
	if (shape == 0) {
		d = max(abs(length(UV) - (1.0 - STROKE - EDGE)) - STROKE, BREAK - min(abs(UV.x - UV.y), abs(UV.x + UV.y)) * 0.7071);
	} else if (shape == 1) {
		d = length(UV) - DOT;
	}
	float outline = d;
	if (shape == 2) {
		float line = 1.0 - EDGE - LINE;
		d = min(ask(UV / SIGN) * SIGN, abs(length(UV) - line) - LINE);
		outline = length(UV) - line - LINE;
	}
	float soft = max(fwidth(d), 0.001);
	ALBEDO = source_colour(mix(ink, rim, smoothstep(-soft, soft, d)), OUTPUT_IS_SRGB);
	ALPHA = 1.0 - smoothstep(EDGE - soft, EDGE, outline);
}
"""

## CandidateClient (hud_candidates.gd).
var client: Node = null

var _scene: Node3D = null


## `scene` is the GraphScene, whose volumes hold the nodes.
static func attach(scene: Node3D, client_: Node) -> MultiMeshInstance3D:
	var mark: MultiMeshInstance3D = load("res://scripts/candidate_mark.gd").new()
	mark.name = "CandidateMark"
	mark._scene = scene
	mark.client = client_
	scene.add_child(mark)
	return mark


func _ready() -> void:
	top_level = true  # the glyphs' places are the world's
	cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var quad := QuadMesh.new()
	quad.size = Vector2(2.0, 2.0)
	multimesh = MultiMesh.new()
	multimesh.transform_format = MultiMesh.TRANSFORM_3D
	multimesh.use_custom_data = true
	multimesh.mesh = quad
	var shader := Shader.new()
	shader.code = SHADER
	var material := ShaderMaterial.new()
	material.shader = shader
	material.render_priority = PRIORITY
	material.set_shader_parameter(&"ink", Vector3(INK.r, INK.g, INK.b))
	material.set_shader_parameter(&"rim", Vector3(RIM.r, RIM.g, RIM.b))
	material_override = material
	client.changed.connect(_on_changed)
	_on_changed()


# Another question is open, or none.
func _on_changed() -> void:
	set_physics_process(client.question_open())
	_draw_buffer()


# After the scene's own step, which places the volumes and moves the nodes.
func _physics_process(_delta: float) -> void:
	var clients: Array = []
	var places: Array = []
	var slots := PackedInt64Array()
	var radii := PackedFloat32Array()
	for vid: StringName in _scene.VOLUME_ORDER:
		var src: RefCounted = _scene._sources.get(vid, null)
		if src == null or src.conn == null or src.conn.conn_id != CONN \
				or not VolumePicker.pickable(_scene._volumes.get(vid, null), src):
			continue
		clients.append(src.conn.client)
		places.append(_scene._content_xf(vid))
		slots.append(int(src.slot))
		radii.append(src.node_radius)
	if client.follow(clients, places, slots, radii, Vector2(ConnectionVolumeSource.SIZE_LO, ConnectionVolumeSource.SIZE_HI)):
		_draw_buffer()


func _draw_buffer() -> void:
	var buffer: PackedFloat32Array = client.mark_buffer()
	visible = not buffer.is_empty()
	if not visible:
		return
	multimesh.instance_count = buffer.size() / 16
	multimesh.buffer = buffer
	custom_aabb = client.mark_bounds()
