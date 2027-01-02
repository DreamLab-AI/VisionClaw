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
varying vec3 local_m;
varying flat int region;
varying flat int finish;

// Keep the suit pattern in the local frame of each tracked part.
const int HELMET = 0;
const int JACKET = 1;


void vertex() {
	local_m = VERTEX;
	region = HELMET;
	bool left = false;
#ifndef HAND
	if (UV.y > 0.5) {
		region = JACKET;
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
	finish = pale ? 1 : paint;
	v_ink = vec4(source_colour(pale ? PALE : (paint == 2 || paint == 7 ? DARK : COLOR.rgb), OUTPUT_IS_SRGB), COLOR.a);
}

// Distances are in metres. A pixel of feather keeps seams quiet as the viewer moves.
float inside(float d, float feather) {
	return 1.0 - smoothstep(-feather, feather, d);
}

void fragment() {
	vec3 p = local_m;
	float edge = max(0.0004, length(fwidth(p)) * 0.55);
	float x = abs(p.x);
	vec3 ink = v_ink.rgb;
	vec3 trim = source_colour(DARK, OUTPUT_IS_SRGB);
	vec3 pearl = source_colour(PALE, OUTPUT_IS_SRGB);
	ROUGHNESS = 0.72;
#ifdef HAND
	if (finish == 7 || finish == 1) {
		ink = mix(ink, pearl * 0.45, inside(abs(p.z - 0.045) - 0.003, edge));
	} else {
		// Reinforced tips, knuckle pads and a contrasting wrist seal.
		float pad = inside(abs(p.z + 0.043) - 0.014 + x * 0.12, edge);
		float seam = inside(min(x, abs(x - 0.018)) - 0.0015, edge);
		ink = mix(ink, trim, max(inside(0.014 - p.z, edge), inside(p.z + 0.088, edge)));
		ink = mix(ink, trim, max(pad * 0.65, seam * inside(p.z + 0.047, edge) * 0.7));
	}
#else
	if (region == JACKET) {
		// Dark shoulder yoke, piping and a zip down the whole front. A pale identity band
		// (finish 1) is left plain, so the zip is missing only where a band is pale.
		float bib = p.y + 0.212 - x * 0.42;
		float piping = inside(abs(bib) - 0.003, edge);
		float zip = inside(x - 0.004, edge) * step(p.z, 0.0);
		float hem = inside(p.y + 0.504, edge);
		float panel = inside(0.106 + (p.y + 0.45) * 0.22 - x, edge);
		if (finish != 1) {
			ink = mix(ink, trim, max(panel * 0.52, zip * 0.84));
			ink = mix(ink, trim, max(inside(-bib, edge) * 0.73, hem));
			ink = mix(ink, pearl, 0.78 * piping);
			ink = mix(ink, trim, inside(-p.y - 0.089, edge));
			ink = mix(ink, v_ink.rgb, inside(abs(p.y + 0.080) - 0.005, edge));
			// Small hollow diamond on one breast, distinct from the horizontal bands.
			float badge = abs(p.x - 0.079) + abs(p.y + 0.213);
			if (p.z < 0.0) ink = mix(ink, pearl, inside(abs(badge - 0.015) - 0.004, edge));
		}
	} else if (finish == 2) {
		// Visor glass with a cool upper reflection and a pair of tapered highlights.
		float sky = smoothstep(-0.013, 0.033, p.y);
		float shine = inside(abs(x - 0.045 - p.y * 0.5) - 0.005, edge);
		ink = mix(trim, source_colour(vec3(0.22, 0.53, 0.69), OUTPUT_IS_SRGB), sky);
		ink = mix(ink, pearl, shine * sky * 0.55);
		ROUGHNESS = 0.28;
	} else if (finish != 1) {
		// A wraparound strap meets circular ear covers on either side.
		float ear = length(p.yz - vec2(-0.009, 0.089));
		float strap = inside(abs(p.y - 0.004) - 0.017, edge);
		ink = mix(ink, trim, max(strap, inside(ear - 0.039, edge)));
		ink = mix(ink, pearl, inside(abs(ear - 0.030) - 0.004, edge));
		ink = mix(ink, v_ink.rgb, inside(ear - 0.017, edge));
		ink = mix(ink, trim, inside(p.y + 0.093 + x * 0.32, edge));
		if (p.z < 0.04) {
			float vent = abs(abs(p.y + 0.067 + 0.25 * x) - 0.006) - 0.002;
			ink = mix(ink, trim, inside(max(vent, x - 0.029), edge));
		}
	}
#endif
	ALBEDO = ink;
#ifdef FADED
	ALPHA = v_ink.a;
#endif
}
