// The role frames of every agent, and the rings on the floor under people who are too close to be
// shown (scripts/crowd_view.gd). An instance is one strut of one frame, a
// square bar along its Y axis placed in the agent's own space; INSTANCE_CUSTOM.r is the agent's entry
// below, and .g is 1 for a round bar. As a bar has one colour all over, only its outline shows, so it is drawn as a strip of two
// triangles that faces the wearer and is as wide and as long as the bar looks from there.
const int AGENTS = 136;            // MAX_FRAMES and MAX_RINGS in crowd_view.gd

uniform vec4 places[AGENTS];       // where the agent is, and its size
uniform vec4 tints[AGENTS] : source_color; // its role's colour, and how solid it is

varying flat vec4 v_ink;

void vertex() {
	int agent = clamp(int(INSTANCE_CUSTOM.r + 0.5), 0, AGENTS - 1);
	vec3 at = (MODEL_MATRIX * vec4(0.0, VERTEX.y, 0.0, 1.0)).xyz;
	vec3 to_eye = normalize(MAIN_CAM_INV_VIEW_MATRIX[3].xyz - places[agent].xyz - at * places[agent].w);
	vec3 bar = normalize(MODEL_MATRIX[1].xyz);
	// Seen from the end it has no direction across, and any will do.
	vec3 side = normalize(cross(bar, to_eye) + MODEL_MATRIX[0].xyz * 1e-3);
	vec3 along = cross(to_eye, side);
	vec3 a = MODEL_MATRIX[0].xyz;
	vec3 b = MODEL_MATRIX[2].xyz;
	if (INSTANCE_CUSTOM.g > 0.5) {
		at += side * VERTEX.x * length(a);
	} else {
		at += side * VERTEX.x * (abs(dot(a, side)) + abs(dot(b, side)));
		// The end of the bar that shows.
		at += along * sign(VERTEX.y) * 0.5 * (abs(dot(a, along)) + abs(dot(b, along)));
	}
	VERTEX = (VIEW_MATRIX * vec4(places[agent].xyz + at * places[agent].w, 1.0)).xyz;
	v_ink = tints[agent];
}

void fragment() {
	ALBEDO = v_ink.rgb;
#ifdef FADED
	ALPHA = v_ink.a;
#endif
}
