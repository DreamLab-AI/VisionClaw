// The crystal of every agent (scripts/crowd_view.gd). COLOR is the colour of its state and how
// solid it is, INSTANCE_CUSTOM.r how much it shines of its own.
#include "res://materials/linear_colour.gdshaderinc"

varying flat vec4 v_ink;
varying flat float v_glow;

void vertex() {
	v_ink = vec4(source_colour(COLOR.rgb, OUTPUT_IS_SRGB), COLOR.a);
	v_glow = INSTANCE_CUSTOM.r;
}

void fragment() {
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
