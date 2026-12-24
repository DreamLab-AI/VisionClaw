shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_never, shadows_disabled, skip_vertex_transform;

// Many labels in one draw call (scripts/text_batch.gd). An instance is one letter of one
// label: its transform puts it in the label's plane in metres, with the label's number in z.
// The label's place and colours are the entries of that number.

const int LABELS = 48;             // MAX_LABELS in text_batch.gd
const float RANGE_PX = 10.0;       // FIELD_RANGE in text_batch.gd

// No smaller copies: averaging a distance field thins the strokes of small print.
uniform sampler2D atlas : filter_linear, repeat_disable;
uniform vec4 places[LABELS];
uniform vec4 tints[LABELS] : source_color;
uniform vec4 edges[LABELS] : source_color;
uniform vec2 sizes[LABELS];        // share of the label's size, and of its later lines' ink

varying flat vec4 v_tint;
varying flat float v_grow;

void vertex() {
	vec3 at = (MODEL_MATRIX * vec4(VERTEX, 1.0)).xyz;
	int label = clamp(int(at.z + 0.5), 0, LABELS - 1);
	vec4 v = VIEW_MATRIX * vec4(places[label].xyz, 1.0);
	v.xy += at.xy * sizes[label].x;
	VERTEX = v.xyz;
	NORMAL = vec3(0.0, 0.0, 1.0);
	// Letter rectangles are whole atlas pixels, which half floats keep exactly.
	UV = (INSTANCE_CUSTOM.xy + UV * INSTANCE_CUSTOM.zw) / vec2(textureSize(atlas, 0));
	v_grow = COLOR.r;
	v_tint = tints[label];
	if (COLOR.r > 0.0) {
		// The outline fades with its letters; alone it is a black smudge.
		v_tint = vec4(edges[label].rgb, edges[label].a * tints[label].a);
	}
	// COLOR.g is 0 for a letter of the first line.
	v_tint.a *= mix(1.0, sizes[label].y, COLOR.g);
}

void fragment() {
	vec4 field = texture(atlas, UV);
	float d = max(min(field.r, field.g), min(max(field.r, field.g), field.b)) - 0.5;
	// Screen pixels to one field range, so the edge stays one pixel soft at any distance.
	vec2 px = vec2(RANGE_PX) / vec2(textureSize(atlas, 0)) / fwidth(UV);
	// A little over the half: strokes about a pixel wide would otherwise come out grey.
	float a = clamp((d + v_grow) * max(0.5 * (px.x + px.y), 1.0) + 0.65, 0.0, 1.0);
	ALBEDO = v_tint.rgb;
	ALPHA = v_tint.a * a;
}
