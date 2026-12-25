//! The headset's shared settings: the ONE definition of their range, step and default.
//!
//! The values are stored in the `visual` settings document under `headset`. The desktop's registry
//! and the headset's panel both load the JSON emitted from here ([`fields_json`]), and the server
//! refuses a write outside the range ([`check_visual_patch`]).

use serde_json::{json, Value};

/// One numeric headset setting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadsetField {
    /// Key below `headset` in the `visual` document.
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    /// Printed after the value.
    pub unit: &'static str,
    pub min: u32,
    pub max: u32,
    pub step: u32,
    pub default: u32,
}

/// How wide the space is that one stands in after Enter, in metres; it is half as high.
///
/// A room is entered facing any way, so its corners count: at the largest value they are 46.7 m
/// from where it was entered, inside the 49.5 m that the presence protocol carries
/// (`ROOM_HALF_EXTENT_M`).
pub const ROOM_WIDTH_M: HeadsetField = HeadsetField {
    key: "roomWidthM",
    label: "Room Size (m)",
    description: "How wide the graph is around somebody who has entered it in the headset, in metres; it is half as high. Everybody gets this size who has not chosen one in the headset",
    unit: "m",
    min: 6,
    max: 66,
    step: 6,
    default: 60,
};

pub const FIELDS: &[HeadsetField] = &[ROOM_WIDTH_M];

/// Refuses a patch of the `visual` document that sets a headset setting to anything but a number
/// in its range. Other keys are not looked at: the document is the clients' own.
pub fn check_visual_patch(patch: &Value) -> Result<(), String> {
    let Some(headset) = patch.get("headset") else {
        return Ok(());
    };
    if !headset.is_object() {
        return Err("headset must be an object".to_string());
    }
    for f in FIELDS {
        let Some(v) = headset.get(f.key) else {
            continue;
        };
        if !v
            .as_f64()
            .is_some_and(|n| n >= f64::from(f.min) && n <= f64::from(f.max))
        {
            return Err(format!(
                "headset.{} must be a number from {} to {}",
                f.key, f.min, f.max
            ));
        }
    }
    Ok(())
}

/// The document both clients load.
pub fn fields_json() -> Value {
    let rows: Vec<Value> = FIELDS
        .iter()
        .map(|f| {
            json!({
                "default": f.default, "description": f.description, "key": f.key,
                "label": f.label, "max": f.max, "min": f.min, "step": f.step, "unit": f.unit,
            })
        })
        .collect();
    json!({
        "fields": rows,
        "generatedFrom": "visionclaw_domain::types::headset_config::FIELDS",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const COPIES: &[&str] = &[
        "client/src/features/control-center/registry/headsetFields.json",
        "xr-client/data/headset_fields.json",
    ];

    fn copy(rel: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel)
    }

    fn document() -> String {
        serde_json::to_string_pretty(&fields_json()).unwrap() + "\n"
    }

    /// Regenerate with `cargo test -p visionclaw-domain -- --ignored regenerate_headset_field_copies`.
    #[test]
    fn the_committed_headset_copies_are_current() {
        for rel in COPIES {
            assert_eq!(
                std::fs::read_to_string(copy(rel)).unwrap(),
                document(),
                "{rel}"
            );
        }
    }

    #[test]
    #[ignore = "writes the committed JSON copies"]
    fn regenerate_headset_field_copies() {
        for rel in COPIES {
            std::fs::write(copy(rel), document()).unwrap();
        }
    }

    #[test]
    fn the_room_goes_from_six_metres_past_sixty_and_is_sixty_unless_changed() {
        let f = ROOM_WIDTH_M;
        assert_eq!((f.min, f.default), (6, 60));
        assert!(f.max > 60);
        for v in [f.default, f.max] {
            assert_eq!((v - f.min) % f.step, 0, "{v} is on the steps");
        }
    }

    #[test]
    fn a_room_outside_the_range_is_refused_and_both_ends_are_taken() {
        let patch = |v: Value| json!({"headset": {"roomWidthM": v}, "glow": {"intensity": 900}});
        for good in [json!(6), json!(60), json!(66), json!(7.5)] {
            assert_eq!(check_visual_patch(&patch(good.clone())), Ok(()), "{good}");
        }
        for bad in [
            json!(5.9),
            json!(66.1),
            json!(-60),
            json!("60"),
            json!(null),
        ] {
            assert!(check_visual_patch(&patch(bad.clone())).is_err(), "{bad}");
        }
        assert!(check_visual_patch(&json!({"headset": 60})).is_err());
        assert_eq!(
            check_visual_patch(&json!({"glow": {"intensity": 1}})),
            Ok(())
        );
    }
}
