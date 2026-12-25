// The role frames and pointers of every agent, and the rings on the floor under people who are too
// close to be shown (scripts/crowd_view.gd). An instance is one strut of one frame, placed in the
// agent's own space with its length along Y; INSTANCE_CUSTOM.r is the agent's entry below. As a strut
// has one colour all over, only its outline shows, so it is drawn as two triangles that face the
// wearer and are as wide and as long as it looks from there. INSTANCE_CUSTOM.g is its kind:
// 0 a square bar;
// 1 a piece of a square hoop, X pointing outwards. It ends where the next one begins, cut along the
//   same line, so a faded hoop shows no joints;
// 2 the same of a round hoop;
// 3 the pointer, a cone that the entry in `aims` turns.
const int AGENTS = 136;            // MAX_FRAMES and MAX_RINGS in crowd_view.gd
const float HALF_PIECE = 0.11219974; // PI / RING_SEGMENTS in agent_role.gd

uniform vec4 places[AGENTS];       // where the agent is, and its size
uniform vec4 tints[AGENTS] : source_color; // its role's colour, and how solid it is
uniform vec4 aims[AGENTS];         // where its pointer points, and 1 if it has one

varying flat vec4 v_ink;

void vertex() {
	int agent = clamp(int(INSTANCE_CUSTOM.r + 0.5), 0, AGENTS - 1);
	int kind = int(INSTANCE_CUSTOM.g + 0.5);
	vec3 a = MODEL_MATRIX[0].xyz;
	vec3 b = MODEL_MATRIX[2].xyz;
	vec3 bar = kind == 3 ? (aims[agent].w > 0.5 ? aims[agent].xyz : vec3(0.0, 1.0, 0.0)) : normalize(MODEL_MATRIX[1].xyz);
	vec3 at = kind == 3 ? bar * MODEL_MATRIX[3].y : (MODEL_MATRIX * vec4(0.0, VERTEX.y, 0.0, 1.0)).xyz;
	if (kind == 1 || kind == 2) {
		// What the two pieces that meet here have in common: the hoop's own direction at the joint.
		float turn = sign(VERTEX.y) * HALF_PIECE;
		vec3 ahead = bar * cos(turn) - normalize(a) * sin(turn);
		a = a * cos(turn) + bar * sin(turn) * length(a);
		bar = ahead;
	}
	vec3 to_eye = normalize(MAIN_CAM_INV_VIEW_MATRIX[3].xyz - places[agent].xyz - at * places[agent].w);
	// Seen from the end it has no direction across, and any will do.
	vec3 across = kind == 3 ? vec3(bar.y, bar.z, bar.x) : a;
	vec3 side = normalize(cross(bar, to_eye) + across * 1e-3);
	vec3 along = cross(to_eye, side);
	if (kind == 3) {
		// A kite: the tip, the two sides of the base, and as much of the base as shows behind them.
		float radius = length(a);
		float tall = length(MODEL_MATRIX[1].xyz);
		float shows = radius * abs(dot(bar, to_eye));
		at -= bar * tall * 0.5;
		if (VERTEX.x * VERTEX.y < 0.0) {
			at += side * sign(VERTEX.x) * radius;
		} else if (VERTEX.y < 0.0) {
			at -= along * shows;
		} else {
			at += bar * tall + along * max(shows - tall * dot(bar, along), 0.0);
		}
		at *= aims[agent].w;
	} else if (kind == 2) {
		at += side * VERTEX.x * length(a);
	} else {
		at += side * VERTEX.x * (abs(dot(a, side)) + abs(dot(b, side)));
		if (kind == 0) {
			// The end of the bar that shows.
			at += along * sign(VERTEX.y) * 0.5 * (abs(dot(a, along)) + abs(dot(b, along)));
		}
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
