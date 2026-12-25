// The crystal of every agent (scripts/crowd_view.gd). COLOR is the colour of its state and how
// solid it is, INSTANCE_CUSTOM.r how much it shines of its own. With DISC it is a triangle round a
// disc (NodeLod.disc_mesh) that faces the wearer and is lit as the ball it stands for.
#include "res://materials/linear_colour.gdshaderinc"

varying flat vec4 v_ink;
varying flat float v_glow;

void vertex() {
	v_ink = vec4(source_colour(COLOR.rgb, OUTPUT_IS_SRGB), COLOR.a);
	v_glow = INSTANCE_CUSTOM.r;
#ifdef DISC
	// Towards the main camera itself and not along its axis: off to the side a ball's outline is
	// drawn longer, and so is this. Both eyes see one picture, as in node_impostor.gdshader.
	float size = length(MODEL_MATRIX[0].xyz);
	vec3 ahead = normalize(MAIN_CAM_INV_VIEW_MATRIX[3].xyz - MODEL_MATRIX[3].xyz);
	vec3 right = normalize(cross(MAIN_CAM_INV_VIEW_MATRIX[1].xyz, ahead));
	MODELVIEW_MATRIX = VIEW_MATRIX * mat4(vec4(right * size, 0.0), vec4(cross(ahead, right) * size, 0.0),
			vec4(ahead * size, 0.0), MODEL_MATRIX[3]);
	MODELVIEW_NORMAL_MATRIX = mat3(MODELVIEW_MATRIX);
#endif
}

void fragment() {
#ifdef DISC
	vec2 at = vec2(UV.x * 2.0 - 1.0, 1.0 - UV.y * 2.0);
	float off = dot(at, at);
	if (off > 1.0) {
		discard;
	}
	// Against the line of sight, or the rim would shine on one side only.
	vec3 across = normalize(cross(vec3(0.0, 1.0, 0.0), VIEW));
	NORMAL = across * at.x + cross(VIEW, across) * at.y + VIEW * sqrt(1.0 - off);
#endif
	ALBEDO = v_ink.rgb;
	METALLIC = 0.3;
	ROUGHNESS = 0.15;
	RIM = 0.5;
	RIM_TINT = 0.4;
	EMISSION = v_ink.rgb * v_glow;
#ifdef FADED
	ALPHA = v_ink.a;
#endif
}
