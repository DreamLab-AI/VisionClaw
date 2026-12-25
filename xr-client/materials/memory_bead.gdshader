shader_type spatial;
// Route beads, halos and the comet head/glow (XR WP7): camera-facing discs on
// the cloud's one-triangle sprite (BEAD_TRIANGLES in memory_route.rs). Its rings
// (answer, beat pulse, root, sidecar marks) are drawn with them: one whose alpha
// is RING more than its weight is a ring, its outer edge at the instance's radius.
// Unshaded and additive, a sphere would draw as this same flat disc, and a
// coarse one shows its facets. Billboarded on the MAIN camera so both eyes see
// the same disc (per-eye billboards shear in stereo). Glow is emissive
// geometry only (XR-client Invariant 2); no screen-space pass.
// Drawn over the scene like the desktop overlay (depthTest false): no depth
// test, so the opaque glass nodes cannot hide the route; ordering comes from
// render_priority (memory_route.rs ROUTE_RENDER_PRIORITY, below the HUD's
// OVERLAY_RENDER_PRIORITY). Depth test is pipeline state of the one multiview
// draw, so both eyes agree.
render_mode blend_add, unshaded, cull_disabled, depth_draw_never, depth_test_disabled, shadows_disabled, fog_disabled;

// Where the edge fade starts, as a fraction of the radius.
uniform float edge : hint_range(0.0, 1.0) = 0.55;
uniform float inner = 0.82;   // of a ring: three.js RingGeometry(0.82, 1)

const float RING = 2.0;       // RING_ALPHA in memory_route.rs
const float ROOM = 1.1;       // the sprite just holds a disc, and a ring's edge is softened outwards

varying flat float v_ring;

void vertex() {
	v_ring = step(RING - 0.5, COLOR.a);
	float s = length(MODEL_MATRIX[0].xyz) * mix(1.0, ROOM, v_ring);
	MODELVIEW_MATRIX = VIEW_MATRIX * mat4(
		MAIN_CAM_INV_VIEW_MATRIX[0] * s,
		MAIN_CAM_INV_VIEW_MATRIX[1] * s,
		MAIN_CAM_INV_VIEW_MATRIX[2] * s,
		MODEL_MATRIX[3]);
}

void fragment() {
	float d = length(UV - vec2(0.5)) * 2.0;
	float a = COLOR.a * (1.0 - smoothstep(edge, 1.0, d));
	float r = d * ROOM;
	float aa = fwidth(r);
	if (v_ring > 0.5) {
		a = (COLOR.a - RING) * smoothstep(inner - aa, inner + aa, r) * (1.0 - smoothstep(1.0 - aa, 1.0 + aa, r));
	}
	if (a <= 0.004) {
		discard;
	}
	ALBEDO = COLOR.rgb;
	ALPHA = a;
}
