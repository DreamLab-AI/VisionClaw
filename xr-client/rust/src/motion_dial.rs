//! The Motion dial (ADR-2189): how lively the layout is, for everyone. It writes the desktop's
//! numbers from the desktop's rule (`registry/macros.ts`); both load
//! `tests/motion-dial-parity.json`.

/// One press of − or +, as a share of the dial's travel.
pub const STEP: f64 = 0.1;

/// Where the dial stands, 0 to 1, read from the number that acts: `global_speed` with adaptive
/// speed on, `damping` without it.
pub fn position(adaptive_speed: bool, global_speed: f64, damping: f64) -> f64 {
    let at = if adaptive_speed {
        (global_speed - 0.05) / 1.95
    } else {
        (0.98 - damping) / 0.33
    };
    at.clamp(0.0, 1.0)
}

/// The physics settings the dial stores at `at`.
pub fn writes(at: f64) -> [(&'static str, f64); 3] {
    [
        ("globalSpeed", 0.05 + at * 1.95),
        ("damping", 0.98 - at * 0.33),
        ("temperature", 0.6 * at),
    ]
}

/// What one press writes from `at`, or `None` when the dial is at that end already.
pub fn press(at: f64, direction: i64) -> Option<[(&'static str, f64); 3]> {
    let to = (at + STEP * direction.signum() as f64).clamp(0.0, 1.0);
    ((to - at).abs() > 1e-4).then(|| writes(to))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn the_dial_matches_the_shared_parity_fixture() {
        let v: Value =
            serde_json::from_str(include_str!("../../../tests/motion-dial-parity.json")).unwrap();
        let num = |x: &Value| x.as_f64().unwrap();
        for row in v["writes"].as_array().unwrap() {
            for (name, value) in writes(num(&row["at"])) {
                let want = num(&row["writes"][name]);
                assert!((value - want).abs() < 1e-9, "{name}: {value} vs {want}");
            }
        }
        for row in v["reads"].as_array().unwrap() {
            let at = position(
                row["adaptiveSpeed"].as_bool().unwrap(),
                num(&row["globalSpeed"]),
                num(&row["damping"]),
            );
            assert!((at - num(&row["at"])).abs() < 1e-9, "{row}: {at}");
        }
    }

    #[test]
    fn a_press_moves_a_tenth_and_stops_at_the_ends() {
        let up = press(0.5, 1).unwrap();
        assert!((up[0].1 - writes(0.6)[0].1).abs() < 1e-9);
        assert!(press(1.0, 1).is_none());
        assert!(press(0.0, -1).is_none());
        assert_eq!(press(0.95, 1).unwrap()[2].1, writes(1.0)[2].1);
    }
}
