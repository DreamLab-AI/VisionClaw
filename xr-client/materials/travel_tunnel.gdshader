shader_type spatial;
// Darkens the edge of the view while flying fast (travel_tunnel.gd). By the angle from
// straight ahead, so that both eyes get the same.
render_mode unshaded, cull_disabled, depth_test_disabled, depth_draw_never, shadows_disabled, fog_disabled;

uniform float strength : hint_range(0.0, 1.0) = 0.0;
uniform float open_rad = 0.38;
uniform float shut_rad = 0.7;

void fragment() {
	float off = acos(clamp(dot(normalize(-VIEW), vec3(0.0, 0.0, -1.0)), -1.0, 1.0));
	ALBEDO = vec3(0.0);
	ALPHA = strength * smoothstep(open_rad, shut_rad, off);
}
