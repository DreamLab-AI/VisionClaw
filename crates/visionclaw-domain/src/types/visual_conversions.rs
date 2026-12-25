//! Visual settings whose UNIT changed (ADR-2272): the old key, the new key and the curve between.
//!
//! A scale that code used to apply between the stored number and the screen is taken up by the
//! stored number itself. Such a number gets a new key, filled from the old one while the new one
//! is missing. The old key is never written again, so converting twice, an older browser tab and
//! an older export cannot change the picture: they touch a key that no longer counts.
//!
//! The visual settings are an opaque JSON document to the server. This table is the only thing it
//! knows about them, and the browser reads the same table (`visualConversions.json`) for the copy
//! it keeps itself and for a settings export from before the change.

use serde_json::Value;

/// One old number that goes into a new one.
pub struct Source {
    /// Key within the visual document.
    pub key: &'static str,
    /// What an absent value meant: the default of the time.
    pub was: f64,
    /// Ends of the old slider (of what was sensible, where there was none).
    pub range: (f64, f64),
    /// Still a setting of its own, for something else.
    pub kept: bool,
}

/// What code did with the old number.
pub enum Curve {
    /// Product of the sources times a constant.
    Times(f64),
    /// `v * min(v / full_at, 1) * times`: the edge glow entered both colour and strength.
    Ramped { full_at: f64, times: f64 },
    /// Straight lines through the points, flat beyond the ends.
    Points(&'static [(f64, f64)]),
}

pub struct Conversion {
    pub to: &'static str,
    pub from: &'static [Source],
    pub curve: Curve,
}

const fn old(key: &'static str, was: f64, lo: f64, hi: f64) -> Source {
    Source {
        key,
        was,
        range: (lo, hi),
        kept: false,
    }
}
const fn kept(key: &'static str, was: f64, lo: f64, hi: f64) -> Source {
    Source {
        key,
        was,
        range: (lo, hi),
        kept: true,
    }
}

#[rustfmt::skip]
pub const VISUAL_CONVERSIONS: &[Conversion] = &[
    // world units at a 0.4 font, divided by 0.4 in code -> ems
    Conversion { to: "labels.maxWidthEm", from: &[old("labels.maxLabelWidth", 5.0, 2.0, 20.0)], curve: Curve::Times(2.5) },
    // one slider for tubes and overview lines, through a curve for the lines -> the lines' own opacity
    Conversion { to: "graphView.overviewEdges.opacity", from: &[kept("edges.opacity", 0.15, 0.0, 0.3)], curve: Curve::Points(&[(0.0, 0.0), (0.15, 0.6), (0.3, 1.0)]) },
    // outline = min(0.85, fill * 10)
    Conversion { to: "clusterHulls.outlineOpacity", from: &[kept("clusterHulls.opacity", 0.08, 0.0, 0.5)], curve: Curve::Points(&[(0.0, 0.0), (0.085, 0.85)]) },
    // cloud radius / 5 * 10 graph radii
    Conversion { to: "embeddingCloud.radiusInGraphs", from: &[old("embeddingCloud.cloudScale", 5.0, 0.5, 20.0)], curve: Curve::Times(2.0) },
    // point / 5, in the cloud's own units
    Conversion { to: "embeddingCloud.pointSizeInCloud", from: &[old("embeddingCloud.pointSize", 7.5, 0.5, 25.0)], curve: Curve::Times(0.2) },
    // radians per frame, as a 60 Hz screen shows it -> radians per second
    Conversion { to: "embeddingCloud.rotationRate", from: &[old("embeddingCloud.rotationSpeed", 0.0005, 0.0, 0.005)], curve: Curve::Times(60.0) },
    // emissive colour min(g / 3, 1) at strength 0.15 * g
    Conversion { to: "glow.edgeEmission", from: &[old("glow.edgeGlowStrength", 0.3, 0.0, 3.0)], curve: Curve::Ramped { full_at: 3.0, times: 0.15 } },
    // sin(3 * speed * t) -> radians per second
    Conversion { to: "animations.waveRate", from: &[old("animations.waveSpeed", 1.0, 0.1, 2.0)], curve: Curve::Times(3.0) },
    // the shared node size times the knowledge graph's 2.5
    Conversion { to: "graphTypeVisuals.knowledgeGraph.nodeSize", from: &[kept("nodes.nodeSize", 0.4, 0.1, 1.0), old("graphTypeVisuals.knowledgeGraph.globalScaleMultiplier", 2.5, 2.5, 2.5)], curve: Curve::Times(1.0) },
    // the gems of the largest set took the same product, ontology and agents too
    Conversion { to: "nodes.largestSetSize", from: &[kept("nodes.nodeSize", 0.4, 0.1, 1.0), old("graphTypeVisuals.knowledgeGraph.globalScaleMultiplier", 2.5, 2.5, 2.5)], curve: Curve::Times(1.0) },
    // a gem's glow at rest: bloom * inner glow * glow strength
    Conversion { to: "graphTypeVisuals.knowledgeGraph.gemGlow", from: &[kept("glow.intensity", 0.5, 0.0, 1.5), kept("graphTypeVisuals.knowledgeGraph.innerGlowIntensity", 0.3, 0.3, 0.3), old("graphTypeVisuals.knowledgeGraph.glowStrength", 2.5, 2.5, 2.5)], curve: Curve::Times(1.0) },
    // the swing of its pulse: bloom * the agents' breathing * pulse strength
    Conversion { to: "graphTypeVisuals.knowledgeGraph.gemPulse", from: &[kept("glow.intensity", 0.5, 0.0, 1.5), kept("graphTypeVisuals.agent.breathingAmplitude", 0.4, 0.4, 0.4), kept("animations.pulseStrength", 0.5, 0.1, 2.0)], curve: Curve::Times(1.0) },
];

impl Conversion {
    /// The new number for the old ones (`None`: absent), or `None` when no old number is stored.
    pub fn value(&self, stored: &[Option<f64>]) -> Option<f64> {
        if stored.iter().all(Option::is_none) {
            return None;
        }
        let v: f64 = self
            .from
            .iter()
            .zip(stored)
            .map(|(s, have)| have.unwrap_or(s.was))
            .product();
        let out = match self.curve {
            Curve::Times(k) => v * k,
            Curve::Ramped { full_at, times } => v * (v / full_at).min(1.0) * times,
            Curve::Points(points) => along(points, v),
        };
        Some((out * 1e9).round() / 1e9)
    }
}

fn along(points: &[(f64, f64)], v: f64) -> f64 {
    let (first, last) = (points[0], points[points.len() - 1]);
    if v <= first.0 {
        return first.1;
    }
    for w in points.windows(2) {
        let ((x0, y0), (x1, y1)) = (w[0], w[1]);
        if v <= x1 {
            return y0 + (v - x0) / (x1 - x0) * (y1 - y0);
        }
    }
    last.1
}

fn read<'a>(doc: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.').try_fold(doc, |at, part| at.get(part))
}

fn write(doc: &mut Value, key: &str, value: f64) {
    let mut at = doc;
    for part in key.split('.') {
        if !at.is_object() {
            *at = Value::Object(Default::default());
        }
        at = at
            .as_object_mut()
            .expect("made an object above")
            .entry(part)
            .or_insert(Value::Null);
    }
    *at = serde_json::json!(value);
}

/// Fill every new key that is missing from the old ones. A second run changes nothing.
pub fn fill_new_keys(visual: &mut Value) {
    if !visual.is_object() {
        return;
    }
    for c in VISUAL_CONVERSIONS {
        if read(visual, c.to).is_some_and(|v| !v.is_null()) {
            continue;
        }
        let stored: Vec<Option<f64>> = c
            .from
            .iter()
            .map(|s| read(visual, s.key).and_then(Value::as_f64))
            .collect();
        if let Some(v) = c.value(&stored) {
            write(visual, c.to, v);
        }
    }
}

/// Take the keys that no longer count out of a write, and return their names.
pub fn drop_old_keys(patch: &mut Value) -> Vec<&'static str> {
    let mut dropped = Vec::new();
    for s in VISUAL_CONVERSIONS
        .iter()
        .flat_map(|c| c.from)
        .filter(|s| !s.kept)
    {
        let (parent, leaf) = s.key.rsplit_once('.').expect("every key has a group");
        let mut at = Some(&mut *patch);
        for part in parent.split('.') {
            at = at.and_then(|v| v.get_mut(part));
        }
        if let Some(group) = at.and_then(Value::as_object_mut) {
            if group.remove(leaf).is_some() {
                dropped.push(s.key);
            }
        }
    }
    dropped
}

/// Prepare a stored document for `patch`. The new keys are filled from what was stored before the
/// patch; where nothing was stored, a patch that writes a kept source (`edges.opacity`, say, which
/// from now on is the tubes' alone) pins the new key to the default, or the next fill would take
/// that write for the old, shared meaning.
pub fn ready_for_patch(stored: &mut Value, patch: &Value) {
    fill_new_keys(stored);
    for c in VISUAL_CONVERSIONS {
        if read(stored, c.to).is_none()
            && c.from
                .iter()
                .any(|s| s.kept && read(patch, s.key).is_some())
        {
            let defaults: Vec<Option<f64>> = c.from.iter().map(|s| Some(s.was)).collect();
            if let Some(v) = c.value(&defaults) {
                write(stored, c.to, v);
            }
        }
    }
}

/// The table for the browser, with worked examples (low end, default, one between, high end) that
/// its own reading of the table is tested against.
pub fn visual_conversions_json() -> Value {
    let rows: Vec<Value> = VISUAL_CONVERSIONS
        .iter()
        .map(|c| {
            let from: Vec<Value> = c
                .from
                .iter()
                .map(|s| serde_json::json!({ "key": s.key, "was": s.was, "range": [s.range.0, s.range.1], "kept": s.kept }))
                .collect();
            let curve = match c.curve {
                Curve::Times(times) => serde_json::json!({ "times": times }),
                Curve::Ramped { full_at, times } => serde_json::json!({ "times": times, "fullAt": full_at }),
                Curve::Points(points) => serde_json::json!({ "points": points }),
            };
            let picks: [fn(&Source) -> f64; 4] = [
                |s| s.range.0,
                |s| s.was,
                |s| s.range.0 + (s.range.1 - s.range.0) * 0.375,
                |s| s.range.1,
            ];
            let examples: Vec<Value> = picks
                .iter()
                .map(|pick| {
                    let old: Vec<f64> = c.from.iter().map(pick).collect();
                    let stored: Vec<Option<f64>> = old.iter().copied().map(Some).collect();
                    serde_json::json!([old, c.value(&stored)])
                })
                .collect();
            serde_json::json!({ "to": c.to, "from": from, "curve": curve, "examples": examples })
        })
        .collect();
    super::semantic_config::sort_keys(serde_json::json!({
        "generatedFrom": "crates/visionclaw-domain/src/types/visual_conversions.rs",
        "conversions": rows,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn copy() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../client/src/api/settings/visualConversions.json")
    }
    fn emitted() -> String {
        serde_json::to_string_pretty(&visual_conversions_json()).unwrap() + "\n"
    }

    #[test]
    fn the_new_numbers_are_what_the_code_used_to_make_of_the_old() {
        // The formulas as they stood in the client before ADR-2272.
        let before: &[(&str, fn(&[f64]) -> f64)] = &[
            ("labels.maxWidthEm", |v| v[0] / 0.4),
            ("graphView.overviewEdges.opacity", |v| {
                if v[0] <= 0.15 {
                    v[0] / 0.15 * 0.6
                } else {
                    0.6 + 0.4 * (v[0] - 0.15) / 0.15
                }
            }),
            ("clusterHulls.outlineOpacity", |v| (v[0] * 10.0).min(0.85)),
            ("embeddingCloud.radiusInGraphs", |v| 10.0 * (v[0] / 5.0)),
            ("embeddingCloud.pointSizeInCloud", |v| v[0] / 5.0),
            ("embeddingCloud.rotationRate", |v| v[0] * 60.0),
            ("glow.edgeEmission", |v| (v[0] / 3.0).min(1.0) * 0.15 * v[0]),
            ("animations.waveRate", |v| 3.0 * v[0]),
            ("graphTypeVisuals.knowledgeGraph.nodeSize", |v| v[0] * v[1]),
            ("nodes.largestSetSize", |v| v[0] * v[1]),
            ("graphTypeVisuals.knowledgeGraph.gemGlow", |v| {
                v[0] * v[1] * v[2]
            }),
            ("graphTypeVisuals.knowledgeGraph.gemPulse", |v| {
                v[0] * v[1] * v[2]
            }),
        ];
        assert_eq!(before.len(), VISUAL_CONVERSIONS.len());
        for (c, (to, formula)) in VISUAL_CONVERSIONS.iter().zip(before) {
            assert_eq!(c.to, *to);
            for t in [0.0, 0.1, 0.375, 0.5, 0.9, 1.0] {
                let old: Vec<f64> = c
                    .from
                    .iter()
                    .map(|s| s.range.0 + t * (s.range.1 - s.range.0))
                    .collect();
                let new = c
                    .value(&old.iter().copied().map(Some).collect::<Vec<_>>())
                    .unwrap();
                assert!((new - formula(&old)).abs() < 1e-8, "{to} at {old:?}: {new}");
            }
            let was: Vec<f64> = c.from.iter().map(|s| s.was).collect();
            let new = c
                .value(&was.iter().copied().map(Some).collect::<Vec<_>>())
                .unwrap();
            assert!((new - formula(&was)).abs() < 1e-8, "{to} at its default");
        }
    }

    #[test]
    fn filling_twice_is_filling_once_and_a_stored_new_value_stays() {
        let mut doc = json!({"edges": {"opacity": 0.075}, "embeddingCloud": {"cloudScale": 8.0}, "sceneEffects": {"x": 1}});
        fill_new_keys(&mut doc);
        assert_eq!(doc["graphView"]["overviewEdges"]["opacity"], json!(0.3));
        assert_eq!(doc["embeddingCloud"]["radiusInGraphs"], json!(16.0));
        assert_eq!(
            doc["embeddingCloud"]["cloudScale"],
            json!(8.0),
            "an old client still finds its key"
        );
        assert!(
            doc.get("labels").is_none(),
            "nothing stored, nothing written"
        );
        assert_eq!(doc["sceneEffects"], json!({"x": 1}));
        let once = doc.clone();
        fill_new_keys(&mut doc);
        assert_eq!(doc, once);
        doc["embeddingCloud"]["cloudScale"] = json!(1.0);
        fill_new_keys(&mut doc);
        assert_eq!(doc["embeddingCloud"]["radiusInGraphs"], json!(16.0));
    }

    #[test]
    fn one_stored_factor_is_enough_the_others_count_as_their_defaults() {
        let mut doc = json!({"nodes": {"nodeSize": 0.8}, "graphTypeVisuals": {"knowledgeGraph": {"glowStrength": 5.0}}});
        fill_new_keys(&mut doc);
        let kg = &doc["graphTypeVisuals"]["knowledgeGraph"];
        assert_eq!(kg["nodeSize"], json!(2.0));
        assert_eq!(kg["gemGlow"], json!(0.75));
        assert!(kg.get("gemPulse").is_none());
    }

    #[test]
    fn a_write_from_an_old_tab_loses_only_the_keys_that_no_longer_count() {
        let mut patch = json!({"embeddingCloud": {"cloudScale": 1.0, "opacity": 0.3}, "edges": {"opacity": 0.2}});
        assert_eq!(drop_old_keys(&mut patch), vec!["embeddingCloud.cloudScale"]);
        assert_eq!(
            patch,
            json!({"embeddingCloud": {"opacity": 0.3}, "edges": {"opacity": 0.2}})
        );
    }

    #[test]
    fn a_later_write_of_a_kept_source_does_not_move_the_new_key() {
        let mut stored = json!({});
        ready_for_patch(&mut stored, &json!({"edges": {"opacity": 0.3}}));
        assert_eq!(stored["graphView"]["overviewEdges"]["opacity"], json!(0.6));
        let mut stored = json!({"edges": {"opacity": 0.075}});
        ready_for_patch(&mut stored, &json!({"edges": {"opacity": 0.3}}));
        assert_eq!(
            stored["graphView"]["overviewEdges"]["opacity"],
            json!(0.3),
            "from what was stored"
        );
    }

    #[test]
    fn a_document_that_is_not_an_object_is_left_alone() {
        for mut doc in [json!(null), json!([1]), json!("x")] {
            let before = doc.clone();
            fill_new_keys(&mut doc);
            assert!(drop_old_keys(&mut doc).is_empty());
            assert_eq!(doc, before);
        }
    }

    #[test]
    fn the_committed_copy_is_current() {
        assert_eq!(
            std::fs::read_to_string(copy()).unwrap(),
            emitted(),
            "regenerate visualConversions.json"
        );
    }

    #[test]
    #[ignore = "writes the committed copy; run after changing the table"]
    fn regenerate_visual_conversions() {
        std::fs::write(copy(), emitted()).unwrap();
    }
}
