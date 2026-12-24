// The role frames of every agent (scripts/crowd_view.gd). An instance is one strut or hoop of one frame,
// placed in the agent's own space; INSTANCE_CUSTOM.r is the agent's entry below. With RIBBON a strut
// is a strip along its Y axis that turns about it to face the wearer. As a strut has one colour all
// over, that looks the same.
const int AGENTS = 128;            // MAX_FRAMES in crowd_view.gd

uniform vec4 places[AGENTS];       // where the agent is, and its size
uniform vec4 tints[AGENTS] : source_color; // its role's colour, and how solid it is

varying flat vec4 v_ink;

void vertex() {
	int agent = clamp(int(INSTANCE_CUSTOM.r + 0.5), 0, AGENTS - 1);
#ifdef RIBBON
	vec3 at = (MODEL_MATRIX * vec4(0.0, VERTEX.y, 0.0, 1.0)).xyz;
	vec3 to_eye = MAIN_CAM_INV_VIEW_MATRIX[3].xyz - places[agent].xyz - at * places[agent].w;
	vec3 side = cross(MODEL_MATRIX[1].xyz, to_eye);
	// A square strut is between 1 and 1.41 of its side across.
	at += side / max(length(side), 1e-6) * VERTEX.x * length(MODEL_MATRIX[0].xyz) * 1.2;
#else
	vec3 at = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
#endif
	VERTEX = (VIEW_MATRIX * vec4(places[agent].xyz + at * places[agent].w, 1.0)).xyz;
	v_ink = tints[agent];
}

void fragment() {
	ALBEDO = v_ink.rgb;
#ifdef FADED
	ALPHA = v_ink.a;
#endif
}
