shader_type spatial;
// A bead of one colour that travels between two nodes (scripts/agent_effects.gd): a disc that faces
// the wearer, in one triangle (NodeLod.disc_mesh).
render_mode unshaded, cull_disabled, shadows_disabled;

void vertex() {
	float size = length(MODEL_MATRIX[0].xyz);
	MODELVIEW_MATRIX = VIEW_MATRIX * mat4(MAIN_CAM_INV_VIEW_MATRIX[0] * size, MAIN_CAM_INV_VIEW_MATRIX[1] * size,
			MAIN_CAM_INV_VIEW_MATRIX[2] * size, MODEL_MATRIX[3]);
}

void fragment() {
	if (length(UV * 2.0 - 1.0) > 1.0) {
		discard;
	}
	ALBEDO = COLOR.rgb;
}
