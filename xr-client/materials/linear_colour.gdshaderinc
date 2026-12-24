// What `source_color` does for a uniform, for colours that come with an instance or a vertex.
// `as_is` is OUTPUT_IS_SRGB: the Compatibility renderer works in sRGB and converts nothing.
vec3 source_colour(vec3 srgb, bool as_is) {
	return as_is ? srgb : mix(srgb / 12.92, pow((srgb + 0.055) / 1.055, vec3(2.4)), step(vec3(0.04045), srgb));
}
