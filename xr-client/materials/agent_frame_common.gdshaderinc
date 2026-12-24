// The role frames of every agent (scripts/crowd_view.gd). An instance is one strut or hoop of one frame,
// placed in the agent's own space; INSTANCE_CUSTOM.r is the agent's entry below.
const int AGENTS = 128;            // MAX_FRAMES in crowd_view.gd

uniform vec4 places[AGENTS];       // where the agent is, and its size
uniform vec4 tints[AGENTS] : source_color; // its role's colour, and how solid it is

varying flat vec4 v_ink;

void vertex() {
	int agent = clamp(int(INSTANCE_CUSTOM.r + 0.5), 0, AGENTS - 1);
	vec3 at = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	VERTEX = (VIEW_MATRIX * vec4(places[agent].xyz + at * places[agent].w, 1.0)).xyz;
	v_ink = tints[agent];
}

void fragment() {
	ALBEDO = v_ink.rgb;
#ifdef FADED
	ALPHA = v_ink.a;
#endif
}
