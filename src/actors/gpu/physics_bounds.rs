//! The physics ranges, for the server's own modules.
//!
//! They are defined in the domain crate next to the settings they bound
//! (`visionclaw_domain::types::physics_fields`), where the panels' JSON is emitted from the same
//! table. This module re-exports them and adds what the community detector needs.
//!
//! Velocity's `MAX` is deliberately equal to the force-compute backstop (1000.0), so the backstop
//! only ever catches genuinely divergent frames and never clamps a stored value.

pub use visionclaw_domain::types::physics_fields::*;

/// The known detector of that name, whatever its case.
pub fn detector(name: &str) -> Option<&'static str> {
    CLUSTERING_ALGORITHMS
        .into_iter()
        .find(|known| known.eq_ignore_ascii_case(name))
}

/// What the engine runs for detector settings that may be out of range. The settings route refuses
/// such values; stored documents can still hold them.
pub fn usable_detector(
    algorithm: &str,
    resolution: f32,
    iterations: u32,
) -> (&'static str, f32, u32) {
    (
        detector(algorithm).unwrap_or(CLUSTERING_ALGORITHMS[0]),
        resolution.clamp(CLUSTERING_RESOLUTION.0, CLUSTERING_RESOLUTION.1),
        iterations.clamp(
            CLUSTERING_ITERATIONS.0 as u32,
            CLUSTERING_ITERATIONS.1 as u32,
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unusable_detector_setting_falls_back_inside_the_range() {
        assert_eq!(usable_detector("LOUVAIN", 1.0, 50), ("louvain", 1.0, 50));
        assert_eq!(
            usable_detector("other", 99.0, 0),
            (
                CLUSTERING_ALGORITHMS[0],
                CLUSTERING_RESOLUTION.1,
                CLUSTERING_ITERATIONS.0 as u32
            )
        );
    }
}
