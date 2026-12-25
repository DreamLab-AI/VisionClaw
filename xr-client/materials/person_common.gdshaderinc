// The parts of other people (scripts/crowd_view.gd, meshes in scripts/person_look.gd). COLOR is the
// person's colour and how solid they are, and INSTANCE_CUSTOM.r their mark. UV.x says what a vertex
// is painted with (Paint in person_look.gd).
//
// Head and body are one mesh that stands where the head is: UV.y is 1 for the body, which hangs from
// the neck and turns by INSTANCE_CUSTOM.gb, its own X axis. With HAND the mesh is a right hand,
// INSTANCE_CUSTOM.g is 1 for a left one, and UV.y is how far along X a vertex of the thumb then goes
// to the other side.
#include "res://materials/linear_colour.gdshaderinc"

const vec3 PALE = vec3(0.949, 0.961, 0.980);
const vec3 DARK = vec3(0.063, 0.078, 0.110);

const vec3 NECK = vec3(0.0, -0.11, 0.085); // NECK in person_look.gd

varying vec4 v_ink;

void vertex() {
	bool left = false;
#ifndef HAND
	if (UV.y > 0.5) {
		vec2 right = INSTANCE_CUSTOM.gb;
		mat3 turned = transpose(mat3(MODEL_MATRIX)) * mat3(vec3(right.x, 0.0, right.y), vec3(0.0, 1.0, 0.0), vec3(-right.y, 0.0, right.x));
		VERTEX = NECK + turned * VERTEX;
		NORMAL = turned * NORMAL;
	}
#else
	left = INSTANCE_CUSTOM.g > 0.5;
	VERTEX.x += left ? UV.y : 0.0;
#endif
	int mark = int(INSTANCE_CUSTOM.r + 0.5);
	int paint = int(UV.x + 0.5);
	bool pale = paint == 1 || (paint == 3 && mark >= 4) || (paint >= 4 && paint <= 6 && mark % 4 > paint - 4) || (paint == 7 && left);
	v_ink = vec4(source_colour(pale ? PALE : (paint == 2 || paint == 7 ? DARK : COLOR.rgb), OUTPUT_IS_SRGB), COLOR.a);
}

void fragment() {
	ALBEDO = v_ink.rgb;
	ROUGHNESS = 0.6;
#ifdef FADED
	ALPHA = v_ink.a;
#endif
}
