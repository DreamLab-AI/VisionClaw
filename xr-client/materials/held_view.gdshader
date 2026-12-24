shader_type spatial;
render_mode depth_draw_always, shadows_disabled;

// The wearer's own hands and aim rays in one draw call (scripts/held_view.gd). An instance is
// one bone or one ray; COLOR.a is 1 for a bone.

varying flat vec4 v_colour;

vec3 linear_of(vec3 srgb) {
	return mix(srgb / 12.92, pow((srgb + 0.055) / 1.055, vec3(2.4)), step(vec3(0.04045), srgb));
}

void vertex() {
	v_colour = vec4(linear_of(COLOR.rgb), COLOR.a);
	if (COLOR.a < 0.5) {
		// A ray is as thick at its ends as in its middle.
		VERTEX.xz = length(VERTEX.xz) > 0.01 ? normalize(VERTEX.xz) : vec2(0.0);
		VERTEX.y = sign(VERTEX.y);
	}
}

void fragment() {
	// A ray is one flat colour. A hand is readable in any light, and still shaded enough to
	// show its shape.
	ALBEDO = v_colour.rgb * v_colour.a;
	EMISSION = v_colour.rgb * mix(1.0, 0.35, v_colour.a);
	ROUGHNESS = mix(1.0, 0.8, v_colour.a);
	SPECULAR = 0.5 * v_colour.a;
	// In the see-through pass, where the render priority puts it after the panels.
	ALPHA = 1.0;
}
