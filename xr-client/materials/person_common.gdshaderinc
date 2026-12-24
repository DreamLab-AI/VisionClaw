// The parts of other people (scripts/crowd_view.gd, meshes in scripts/person_look.gd). COLOR is the
// person's colour and how solid they are, and INSTANCE_CUSTOM.r their mark. UV.x says what a vertex
// is painted with (Paint in person_look.gd).
#include "res://materials/linear_colour.gdshaderinc"

const vec3 PALE = vec3(0.949, 0.961, 0.980);
const vec3 DARK = vec3(0.063, 0.078, 0.110);

varying vec4 v_ink;

void vertex() {
	int mark = int(INSTANCE_CUSTOM.r + 0.5);
	int paint = int(UV.x + 0.5);
	bool pale = paint == 1 || (paint == 3 && mark >= 4) || (paint >= 4 && mark % 4 > paint - 4);
	v_ink = vec4(source_colour(pale ? PALE : (paint == 2 ? DARK : COLOR.rgb), OUTPUT_IS_SRGB), COLOR.a);
}

void fragment() {
	ALBEDO = v_ink.rgb;
	ROUGHNESS = 0.6;
#ifdef FADED
	ALPHA = v_ink.a;
#endif
}
