//! The numeric fields of [`PhysicsSettings`]: range, step and default, stated ONCE.
//!
//! [`PHYSICS_FIELDS`] is the single description of what may be stored in each field and what a
//! control offers. The server's validator walks it, and the JSON emitted from it
//! ([`physics_fields_json`]) is what the desktop panel, the desktop's own defaults and the headset
//! read, so none of them can depart from the server. The defaults are taken from
//! [`PhysicsSettings::default`], never typed in again.
//!
//! A value is applied exactly as stored (ADR-2140). Nothing in this table scales it.

use super::layout::LayoutMode;
use super::physics_config::PhysicsSettings;
use crate::models::simulation_params::SimulationParams;

/// `(MIN, MAX)` pair for a single validated physics field.
pub type Bound = (f32, f32);

// --- Core forces ---------------------------------------------------------

/// Hooke-mode spring stiffness (`spring_k`).
pub const SPRING_K: Bound = (0.0, 500.0);

/// Repulsion coefficient (`repel_k`).
pub const REPEL_K: Bound = (0.0, 500.0);

/// Maximum per-node velocity (`max_velocity`).
/// MAX held equal to the force-compute backstop constant so the backstop only
/// fires on genuinely divergent frames.
pub const MAX_VELOCITY: Bound = (0.1, 1000.0);

/// Maximum per-node force magnitude (`max_force`).
pub const MAX_FORCE: Bound = (0.1, 5000.0);

// --- Damping / integration ----------------------------------------------

/// Global velocity damping (`damping`).
pub const DAMPING: Bound = (0.000_001, 1.0);

/// Integration timestep (`dt`).
pub const DT: Bound = (0.001, 0.1);

/// Per-frame cooling rate (`cooling_rate`).
pub const COOLING_RATE: Bound = (0.0, 1.0);

/// Boundary reflection damping (`boundary_damping`).
pub const BOUNDARY_DAMPING: Bound = (0.0, 1.0);

// --- Gravity / temperature ----------------------------------------------

/// Center-gravity strength (`gravity`).
pub const GRAVITY: Bound = (0.0, 5.0);

/// Simulated-annealing temperature (`temperature`).
pub const TEMPERATURE: Bound = (0.0, 1.0);

// --- Spatial / bounds ----------------------------------------------------

/// Soft-cube containment size (`bounds_size`).
pub const BOUNDS_SIZE: Bound = (100.0, 2000.0);

/// Repulsion distance cutoff / spatial-hash radius (`max_repulsion_dist`).
pub const MAX_REPULSION_DIST: Bound = (10.0, 5000.0);

// --- Clustering / SSSP ---------------------------------------------------

/// Raw cluster-force coefficient (`cluster_strength`).
pub const CLUSTER_STRENGTH: Bound = (0.0, 0.02);

/// Community detectors the cohesion force can run (`clustering_algorithm`). The first is the default.
pub const CLUSTERING_ALGORITHMS: [&str; 2] = ["leiden", "louvain"];

/// Modularity resolution of community detection (`clustering_resolution`).
pub const CLUSTERING_RESOLUTION: Bound = (0.1, 10.0);

/// The most rounds of community detection (`clustering_iterations`); it stops when a round gains nothing.
pub const CLUSTERING_ITERATIONS: Bound = (1.0, 1000.0);

/// SSSP rest-length adjustment strength (`sssp_alpha`).
pub const SSSP_ALPHA: Bound = (0.0, 5.0);

// --- Ontology constraints (ADR-2192) ---------------------------------------

/// Weight multiplier on the reasoner-derived constraints (`ontology_constraint_strength`).
/// The constraint actor applies the stored value as stored; the old 0..1 clamp
/// there is this bound, enforced once at the route.
pub const ONTOLOGY_CONSTRAINT_STRENGTH: Bound = (0.0, 1.0);

// --- Ontology layout mode (ADR-2204 D5) -------------------------------------

/// Pull of asserted `subClassOf` edges, scaled by the parent's information content
/// (`hierarchy_affinity`). Default 0 (off); the weight multiplier is `1 + a * IC`, so 4 at most
/// quintuples the weight of the most specific parent's edges.
pub const HIERARCHY_AFFINITY: Bound = (0.0, 4.0);

// --- Edge weighting (ADR-2204 D3) --------------------------------------------

/// Hub damping exponent `α` of evidence mode (`hub_damping`). Default 0 (off).
pub const HUB_DAMPING: Bound = (0.0, 2.0);
/// Lower weight bound of evidence mode (`weight_min`); never above 1, so a mean of 1 exists.
pub const WEIGHT_MIN: Bound = (0.01, 1.0);
/// Upper weight bound of evidence mode (`weight_max`); never below 1.
pub const WEIGHT_MAX: Bound = (1.0, 100.0);

// --- Iterations (integer-valued, expressed as f32 for path-pattern reuse) -

/// Physics solver iterations (`iterations`).
pub const ITERATIONS: Bound = (1.0, 1000.0);

// --- Network ---------------------------------------------------------------

/// Most nodes in one position chunk (`stream_chunk_nodes`).
pub const STREAM_CHUNK_NODES: Bound = (100.0, 20000.0);
/// Move threshold in display units (`stream_move_threshold`); 0 sends any change.
pub const STREAM_MOVE_THRESHOLD: Bound = (0.0, 100.0);
/// Unacknowledged-chunk timeout in milliseconds (`stream_ack_timeout_ms`).
pub const STREAM_ACK_TIMEOUT_MS: Bound = (20.0, 10000.0);

/// `true` if `value` is within `[bound.0, bound.1]` inclusive and finite.
#[inline]
pub fn within(value: f32, bound: Bound) -> bool {
    value.is_finite() && value >= bound.0 && value <= bound.1
}

/// Any finite number: a field the server has never bounded. Stored documents may hold any value,
/// so a bound introduced here would refuse every later write of such a document.
pub const ANY: Bound = (f32::MIN, f32::MAX);
/// Zero or more, with no upper limit.
pub const NOT_NEGATIVE: Bound = (0.0, f32::MAX);
/// More than zero, with no upper limit.
pub const POSITIVE: Bound = (f32::MIN_POSITIVE, f32::MAX);

/// How a slider spreads its range over its track. The number stored is always the number shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Track {
    /// Even steps.
    Linear,
    /// Even ratios: for a range of several decades whose useful values sit near the bottom.
    Log,
}

/// What a slider spans: the range one normally moves in. The number field next to it takes
/// everything the server [accepts](PhysicsField::accepts).
#[derive(Debug, Clone, Copy)]
pub struct Control {
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub track: Track,
    /// The value a plain on/off button stores for "on" (the headset's Hierarchy and Planes).
    pub on: Option<f32>,
}

/// The words of a setting that both panels show, so that it has one name on the desktop and on the
/// headset. Three forces give the hierarchy a shape; the first word of each label tells them apart.
#[derive(Debug, Clone, Copy)]
pub struct Words {
    pub label: &'static str,
    pub description: &'static str,
    /// The field that must act (be above 0) for this one to act.
    pub acts_while: Option<&'static str>,
}

/// One numeric field of the stored physics settings.
#[derive(Clone, Copy)]
pub struct PhysicsField {
    /// Wire name below `physics`, e.g. `dagLevelDistance`.
    pub path: &'static str,
    /// Rust name, used in the validator's messages.
    pub name: &'static str,
    /// What the server accepts. Never narrower than what an existing document may hold.
    pub accepts: Bound,
    /// What a control offers, or `None` for a field without one.
    pub control: Option<Control>,
    /// Set where both panels show the field; the desktop has its own words for the others.
    pub words: Option<Words>,
    /// The stored value.
    pub get: fn(&PhysicsSettings) -> f32,
}

const fn even(min: f32, max: f32, step: f32) -> Option<Control> {
    Some(Control {
        min,
        max,
        step,
        track: Track::Linear,
        on: None,
    })
}
const fn ratio(min: f32, max: f32, step: f32) -> Option<Control> {
    Some(Control {
        min,
        max,
        step,
        track: Track::Log,
        on: None,
    })
}
/// A control that spans exactly what the server accepts.
const fn whole(b: Bound, step: f32) -> Option<Control> {
    even(b.0, b.1, step)
}
const fn switched(min: f32, max: f32, step: f32, on: f32) -> Option<Control> {
    Some(Control {
        min,
        max,
        step,
        track: Track::Linear,
        on: Some(on),
    })
}

macro_rules! field {
    ($path:literal, $name:ident, $accepts:expr, $control:expr) => {
        PhysicsField {
            path: $path,
            name: stringify!($name),
            accepts: $accepts,
            control: $control,
            words: None,
            get: |p| p.$name as f32,
        }
    };
    ($path:literal, $name:ident, $accepts:expr, $control:expr, $words:expr) => {
        PhysicsField {
            words: Some($words),
            ..field!($path, $name, $accepts, $control)
        }
    };
}

const fn words(
    label: &'static str,
    acts_while: Option<&'static str>,
    description: &'static str,
) -> Words {
    Words {
        label,
        description,
        acts_while,
    }
}

/// Every numeric field at the top level of [`PhysicsSettings`]; the semantic forces have their
/// own table of the same kind ([`super::semantic_config::FIELDS`]).
#[rustfmt::skip]
pub const PHYSICS_FIELDS: &[PhysicsField] = &[
    field!("springK", spring_k, SPRING_K, even(0.0, 100.0, 0.5)),
    field!("springKKnowledge", spring_k_knowledge, ANY, even(0.0, 10.0, 0.1)),
    field!("springKOntology", spring_k_ontology, ANY, even(0.0, 10.0, 0.1)),
    field!("springKAgent", spring_k_agent, ANY, even(0.0, 10.0, 0.1)),
    field!("repelK", repel_k, REPEL_K, whole(REPEL_K, 10.0)),
    field!("repulsionSameDomain", repulsion_same_domain, NOT_NEGATIVE, even(0.0, 2.0, 0.01)),
    field!("repulsionCrossDomain", repulsion_cross_domain, NOT_NEGATIVE, even(0.0, 30.0, 0.1)),
    field!("repulsionOneWithoutDomain", repulsion_one_without_domain, NOT_NEGATIVE, even(0.0, 10.0, 0.01)),
    field!("repulsionBothWithoutDomain", repulsion_both_without_domain, NOT_NEGATIVE, even(0.0, 15.0, 0.01)),
    field!("restLength", rest_length, POSITIVE, even(1.0, 400.0, 1.0)),
    field!("centerGravityK", center_gravity_k, NOT_NEGATIVE, even(0.0, 1.0, 0.01)),
    field!("gravity", gravity, GRAVITY, even(0.0, 0.01, 0.0001)),
    field!("maxForce", max_force, MAX_FORCE, even(1.0, 2000.0, 1.0)),
    field!("maxVelocity", max_velocity, MAX_VELOCITY, even(1.0, 500.0, 1.0)),
    field!("dt", dt, DT, whole(DT, 0.001)),
    // Stored, but nothing on the way to the GPU reads it: no control.
    field!("iterations", iterations, NOT_NEGATIVE, None),
    field!("warmupIterations", warmup_iterations, NOT_NEGATIVE, even(0.0, 500.0, 10.0)),
    field!("coolingRate", cooling_rate, COOLING_RATE, even(0.0, 0.01, 0.0001)),
    field!("globalSpeed", global_speed, ANY, even(0.0, 5.0, 0.01)),
    field!("damping", damping, DAMPING, even(0.01, 1.0, 0.01)),
    field!("temperature", temperature, TEMPERATURE, whole(TEMPERATURE, 0.05)),
    field!("maxRepulsionDist", max_repulsion_dist, MAX_REPULSION_DIST, even(10.0, 800.0, 10.0)),
    field!("separationRadius", separation_radius, NOT_NEGATIVE, even(0.0, 20.0, 0.1)),
    field!("gridCellSize", grid_cell_size, ANY, even(1.0, 200.0, 1.0)),
    field!("repulsionSofteningEpsilon", repulsion_softening_epsilon, ANY, even(0.0, 0.001, 0.00001)),
    field!("boundsSize", bounds_size, BOUNDS_SIZE, whole(BOUNDS_SIZE, 50.0)),
    field!("boundaryDamping", boundary_damping, BOUNDARY_DAMPING, whole(BOUNDARY_DAMPING, 0.01)),
    field!("scalingRatio", scaling_ratio, ANY, ratio(0.01, 100.0, 0.01)),
    field!("ssspAlpha", sssp_alpha, SSSP_ALPHA, whole(SSSP_ALPHA, 0.1)),
    field!("axisCompressionZ", axis_compression_z, ANY, even(0.05, 1.0, 0.05)),
    field!("dagBiasK", dag_bias_k, ANY, switched(0.0, 2.0, 0.05, 0.6),
        words("Spheres: pull", None, "A sphere around the middle for each depth of the hierarchy. 0 is off, except in the radial mode")),
    field!("dagLevelDistance", dag_level_distance, ANY, even(10.0, 200.0, 10.0),
        words("Spheres: distance between spheres", Some("dagBiasK"), "From one sphere to the next. Acts while Spheres: pull is above 0 or the mode is radial")),
    field!("planeBiasK", plane_bias_k, ANY, switched(0.0, 2.0, 0.05, 1.0)),
    field!("planeSpacing", plane_spacing, ANY, even(0.0, 200.0, 10.0)),
    field!("layerBiasK", layer_bias_k, ANY, even(0.0, 2.0, 0.05),
        words("Floors: pull", None, "A flat floor for each depth of the hierarchy, one above the other. 0 is off, except in the hierarchical modes")),
    field!("layerSpacing", layer_spacing, ANY, even(10.0, 200.0, 10.0),
        words("Floors: height between floors", Some("layerBiasK"), "From one floor to the next. Acts while Floors: pull is above 0 or the mode is hierarchical")),
    field!("alignmentStrength", alignment_strength, ANY, None),
    field!("constraintRampFrames", constraint_ramp_frames, NOT_NEGATIVE, even(0.0, 300.0, 5.0)),
    field!("constraintMaxForcePerNode", constraint_max_force_per_node, ANY, even(0.0, 500.0, 5.0)),
    field!("ontologyConstraintStrength", ontology_constraint_strength, ONTOLOGY_CONSTRAINT_STRENGTH, whole(ONTOLOGY_CONSTRAINT_STRENGTH, 0.05)),
    field!("hierarchyAffinity", hierarchy_affinity, HIERARCHY_AFFINITY, None),
    field!("hubDamping", hub_damping, HUB_DAMPING, None),
    field!("weightMin", weight_min, WEIGHT_MIN, None),
    field!("weightMax", weight_max, WEIGHT_MAX, None),
    field!("clusterStrength", cluster_strength, CLUSTER_STRENGTH, whole(CLUSTER_STRENGTH, 0.0005)),
    field!("clusterCount", cluster_count, NOT_NEGATIVE, None),
    field!("clusteringResolution", clustering_resolution, CLUSTERING_RESOLUTION, even(0.1, 5.0, 0.1)),
    field!("clusteringIterations", clustering_iterations, CLUSTERING_ITERATIONS, None),
    field!("initialNodeLimit", initial_node_limit, NOT_NEGATIVE, None),
    field!("autoBalanceIntervalMs", auto_balance_interval_ms, NOT_NEGATIVE, None),
    field!("streamChunkNodes", stream_chunk_nodes, STREAM_CHUNK_NODES, whole(STREAM_CHUNK_NODES, 100.0)),
    field!("streamMoveThreshold", stream_move_threshold, STREAM_MOVE_THRESHOLD, even(0.0, 1.0, 0.01)),
    field!("streamAckTimeoutMs", stream_ack_timeout_ms, STREAM_ACK_TIMEOUT_MS, even(20.0, 5000.0, 10.0)),
];

/// Every number that the server does not accept, in words. Empty when all are fine. One that is the
/// same in `stored` is passed over: it was not changed.
pub fn out_of_range(settings: &PhysicsSettings, stored: Option<&PhysicsSettings>) -> Vec<String> {
    PHYSICS_FIELDS
        .iter()
        .filter(|f| stored.is_none_or(|s| (f.get)(s) != (f.get)(settings)))
        .filter_map(|f| {
            let v = (f.get)(settings);
            let (lo, hi) = f.accepts;
            if !v.is_finite() {
                Some(format!(
                    "{} must be a finite number (not NaN or Infinity)",
                    f.name
                ))
            } else if within(v, f.accepts) {
                None
            } else if hi < f32::MAX {
                Some(format!(
                    "{} must be between {lo} and {hi} (got {v})",
                    f.name
                ))
            } else if lo > 0.0 {
                Some(format!("{} must be more than 0 (got {v})", f.name))
            } else {
                Some(format!("{} must not be negative (got {v})", f.name))
            }
        })
        .collect()
}

/// One number that Spread moves.
#[derive(Debug, Clone, Copy)]
pub struct SpreadPart {
    pub path: &'static str,
    /// The LinLog switch this one acts under; `None`: under both.
    pub lin_log: Option<bool>,
    /// What a whole turn of the dial multiplies it by.
    pub turn: f32,
    /// Where the dial begins and ends, for the number that stands for its position.
    pub dial: Option<Bound>,
}

/// Spread, for the desktop's dial and the headset's buttons. It moves the stored numbers by a
/// ratio, never onto a curve: a move by `m` of a turn multiplies each by `turn^m`, and the move back
/// divides by the same. At an end none of them moves, or the one that stopped could not come back.
pub const SPREAD: &[SpreadPart] = &[
    SpreadPart {
        path: "scalingRatio",
        lin_log: Some(true),
        turn: 100.0,
        dial: Some((0.01, 1.0)),
    },
    SpreadPart {
        path: "repelK",
        lin_log: Some(false),
        turn: 10.0,
        dial: Some((40.0, 400.0)),
    },
    SpreadPart {
        path: "restLength",
        lin_log: Some(false),
        turn: 6.0,
        dial: None,
    },
    SpreadPart {
        path: "centerGravityK",
        lin_log: None,
        turn: 0.25,
        dial: None,
    },
];

/// Presses of the headset's button that make one turn of the dial.
pub const SPREAD_PRESSES: u32 = 10;

/// One number that Motion moves.
#[derive(Debug, Clone, Copy)]
pub struct MotionPart {
    pub path: &'static str,
    /// The adaptive speed switch under which this number sets the pace, and so stands for the
    /// dial's position; `None`: it never does.
    pub adaptive: Option<bool>,
    /// The number at the calm end of the dial and at the lively one.
    pub from: f32,
    pub to: f32,
}

/// Motion, for the desktop's dial and the headset's buttons: how lively the layout is. A move by
/// `m` of the dial adds `m` of each number's own range to what is stored. The number that sets the
/// pace stops at its ends, and the others with it; one of the others that reaches an end stays
/// there while the dial goes on.
pub const MOTION: &[MotionPart] = &[
    MotionPart {
        path: "globalSpeed",
        adaptive: Some(true),
        from: 0.05,
        to: 2.0,
    },
    MotionPart {
        path: "damping",
        adaptive: Some(false),
        from: 0.98,
        to: 0.65,
    },
    MotionPart {
        path: "temperature",
        adaptive: None,
        from: 0.0,
        to: 0.6,
    },
];

/// Presses of the headset's button that cross the whole Motion dial.
pub const MOTION_PRESSES: u32 = 10;

fn motion_json() -> serde_json::Value {
    let clean = super::semantic_config::clean_f32;
    let parts: Vec<serde_json::Value> = MOTION
        .iter()
        .map(|p| {
            let mut part = serde_json::json!({
                "path": p.path, "from": clean(p.from), "to": clean(p.to)
            });
            if let Some(on) = p.adaptive {
                part["adaptive"] = on.into();
            }
            part
        })
        .collect();
    serde_json::json!({ "presses": MOTION_PRESSES, "parts": parts })
}

fn spread_json() -> serde_json::Value {
    let clean = super::semantic_config::clean_f32;
    let parts: Vec<serde_json::Value> = SPREAD
        .iter()
        .map(|p| {
            let mut part = serde_json::json!({ "path": p.path, "turn": clean(p.turn) });
            if let Some(on) = p.lin_log {
                part["linLog"] = on.into();
            }
            if let Some((from, to)) = p.dial {
                part["from"] = clean(from);
                part["to"] = clean(to);
            }
            part
        })
        .collect();
    serde_json::json!({ "presses": SPREAD_PRESSES, "parts": parts })
}

/// The table as the JSON document both panels load. `defaults` holds every plain value of the
/// default document (switches and choices too), so a client needs no list of its own.
pub fn physics_fields_json() -> serde_json::Value {
    let clean = super::semantic_config::clean_f32;
    let stored = PhysicsSettings::default();
    let document = serde_json::to_value(&stored).expect("the defaults serialise");
    let fields: Vec<serde_json::Value> = PHYSICS_FIELDS
        .iter()
        .map(|f| {
            let mut row = serde_json::json!({ "path": f.path, "default": clean((f.get)(&stored)) });
            let mut accepts = serde_json::Map::new();
            if f.accepts.0 == f32::MIN_POSITIVE {
                accepts.insert("above".into(), clean(0.0));
            } else if f.accepts.0 > f32::MIN {
                accepts.insert("min".into(), clean(f.accepts.0));
            }
            if f.accepts.1 < f32::MAX {
                accepts.insert("max".into(), clean(f.accepts.1));
            }
            row["accepts"] = accepts.into();
            if let Some(w) = f.words {
                row["label"] = w.label.into();
                row["description"] = w.description.into();
                if let Some(other) = w.acts_while {
                    row["actsWhile"] = other.into();
                }
            }
            // What a stored 0 stands for, by layout mode.
            let zero: serde_json::Map<String, serde_json::Value> = LayoutMode::ALL
                .iter()
                .filter_map(|&mode| {
                    let (_, v) = SimulationParams::numbers_for_a_stored_zero(mode)
                        .into_iter()
                        .find(|(path, _)| *path == f.path)?;
                    let name = serde_json::to_value(mode).ok()?;
                    Some((name.as_str()?.to_string(), clean(v)))
                })
                .collect();
            if !zero.is_empty() {
                row["zeroIs"] = zero.into();
            }
            if document[f.path].is_u64() {
                row["whole"] = true.into();
            }
            if let Some(c) = f.control {
                row["min"] = clean(c.min);
                row["max"] = clean(c.max);
                row["step"] = clean(c.step);
                row["track"] = match c.track {
                    Track::Linear => "linear",
                    Track::Log => "log",
                }
                .into();
                if let Some(on) = c.on {
                    row["on"] = clean(on);
                }
            }
            row
        })
        .collect();
    let mut defaults = serde_json::Map::new();
    if let serde_json::Value::Object(doc) = document {
        for (key, value) in doc {
            match value {
                serde_json::Value::Number(n) => {
                    defaults.insert(key, clean(n.as_f64().unwrap_or(0.0) as f32));
                }
                serde_json::Value::Object(_) | serde_json::Value::Array(_) => {}
                plain => {
                    defaults.insert(key, plain);
                }
            }
        }
    }
    super::semantic_config::sort_keys(serde_json::json!({
        "generatedFrom": "visionclaw_domain::types::physics_fields::PHYSICS_FIELDS",
        "defaults": defaults,
        "autoPause": { "pauseOnEquilibrium": stored.auto_pause.pause_on_equilibrium },
        "fields": fields,
        "layoutModes": LayoutMode::ALL,
        "spread": spread_json(),
        "motion": motion_json(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const COPIES: &[&str] = &[
        "docs/reference/physics-fields.json",
        "client/src/features/control-center/registry/physicsFields.json",
        "xr-client/data/physics_fields.json",
    ];

    fn emitted() -> String {
        serde_json::to_string_pretty(&physics_fields_json()).unwrap() + "\n"
    }
    fn at(rel: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel)
    }

    /// The default document with one field set by its wire name.
    fn with(path: &str, v: f32) -> PhysicsSettings {
        let mut doc = serde_json::to_value(PhysicsSettings::default()).unwrap();
        let whole = doc[path].is_u64();
        doc[path] = if whole {
            serde_json::json!(v as u64)
        } else {
            serde_json::json!(v)
        };
        serde_json::from_value(doc).unwrap_or_else(|e| panic!("{path} = {v}: {e}"))
    }

    #[test]
    fn the_table_has_every_number_of_the_stored_document_once() {
        let doc = serde_json::to_value(PhysicsSettings::default()).unwrap();
        let mut stored: Vec<&str> = doc
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, v)| v.is_number())
            .map(|(k, _)| k.as_str())
            .collect();
        stored.sort();
        let mut listed: Vec<&str> = PHYSICS_FIELDS.iter().map(|f| f.path).collect();
        listed.sort();
        assert_eq!(listed, stored);
    }

    #[test]
    fn each_row_reads_the_field_it_names() {
        for f in PHYSICS_FIELDS {
            let v = (f.get)(&PhysicsSettings::default()) + 1.0;
            assert_eq!((f.get)(&with(f.path, v)), v, "{}", f.path);
        }
    }

    #[test]
    fn a_control_offers_nothing_the_server_refuses_and_leaves_the_default_room() {
        for f in PHYSICS_FIELDS {
            let default = (f.get)(&PhysicsSettings::default());
            assert!(within(default, f.accepts), "{} default {default}", f.path);
            let Some(c) = f.control else { continue };
            assert!(
                c.min < c.max && c.step > 0.0 && c.step <= c.max - c.min,
                "{}",
                f.path
            );
            assert!(
                (c.min..=c.max).contains(&default),
                "{} default {default}",
                f.path
            );
            for v in [c.min, c.max] {
                assert!(
                    out_of_range(&with(f.path, v), None).is_empty(),
                    "{} = {v}",
                    f.path
                );
            }
            // Where the shipped value sits on the slider: a range so wide that all useful values
            // crowd at its foot is of no use to a hand.
            let at = match c.track {
                Track::Linear => (default - c.min) / (c.max - c.min),
                Track::Log => (default / c.min).ln() / (c.max / c.min).ln(),
            };
            let off = default == 0.0;
            assert!(off || at >= 0.04, "{} default at {at}", f.path);
            if let Some(on) = c.on {
                assert!(on > c.min && on <= c.max, "{} on", f.path);
            }
        }
    }

    #[test]
    fn a_value_outside_the_range_is_refused_by_name() {
        for f in PHYSICS_FIELDS.iter().filter(|f| f.accepts.1 < f32::MAX) {
            let above = f.accepts.1 * 2.0 + 1.0;
            let errors = out_of_range(&with(f.path, above), None);
            assert_eq!(errors.len(), 1, "{}", f.path);
            assert!(errors[0].starts_with(f.name), "{}", errors[0]);
        }
        let mut p = PhysicsSettings::default();
        p.scaling_ratio = f32::NAN;
        assert_eq!(
            out_of_range(&p, None).len(),
            1,
            "NaN must never reach the GPU"
        );
    }

    /// In each layout mode one number stands for the dial's position, and the dial's ends are
    /// inside what the server takes.
    #[test]
    fn spread_moves_numbers_of_the_table_and_reads_its_place_from_one() {
        for on in [true, false] {
            let acting = SPREAD.iter().filter(|p| p.lin_log.is_none_or(|l| l == on));
            assert_eq!(acting.filter(|p| p.dial.is_some()).count(), 1);
        }
        for part in SPREAD {
            let field = PHYSICS_FIELDS.iter().find(|f| f.path == part.path);
            let field = field.expect(part.path);
            assert!(part.turn > 0.0 && part.turn != 1.0 && field.control.is_some());
            if let Some((from, to)) = part.dial {
                assert!(from > 0.0 && field.accepts.0 <= from && to <= field.accepts.1);
                assert!((to / from / part.turn - 1.0).abs() < 1e-6, "{}", part.path);
            }
        }
    }

    /// Under either switch one number stands for Motion's position, and both of a number's ends
    /// are inside what the server takes.
    #[test]
    fn motion_moves_numbers_of_the_table_and_reads_its_place_from_one() {
        for on in [true, false] {
            assert_eq!(MOTION.iter().filter(|p| p.adaptive == Some(on)).count(), 1);
        }
        for part in MOTION {
            let field = PHYSICS_FIELDS.iter().find(|f| f.path == part.path);
            let field = field.expect(part.path);
            let (low, high) = (part.from.min(part.to), part.from.max(part.to));
            assert!(low < high && field.accepts.0 <= low && high <= field.accepts.1);
        }
    }

    /// The ranges the server took before the table: a document written under them must still be
    /// writable, so a range may be widened here and never narrowed.
    #[test]
    fn no_range_is_narrower_than_the_server_took_before_the_table() {
        let before = [
            ("springK", 0.0, 500.0),
            ("repelK", 0.0, 500.0),
            ("maxVelocity", 0.1, 1000.0),
            ("maxForce", 0.1, 5000.0),
            ("damping", 0.000_001, 1.0),
            ("dt", 0.001, 0.1),
            ("coolingRate", 0.0, 1.0),
            ("boundaryDamping", 0.0, 1.0),
            ("gravity", 0.0, 5.0),
            ("temperature", 0.0, 1.0),
            ("boundsSize", 100.0, 2000.0),
            ("maxRepulsionDist", 10.0, 5000.0),
            ("clusterStrength", 0.0, 0.02),
            ("clusteringResolution", 0.1, 10.0),
            ("clusteringIterations", 1.0, 1000.0),
            ("ssspAlpha", 0.0, 5.0),
            ("ontologyConstraintStrength", 0.0, 1.0),
            ("hierarchyAffinity", 0.0, 4.0),
            ("hubDamping", 0.0, 2.0),
            ("weightMin", 0.01, 1.0),
            ("weightMax", 1.0, 100.0),
            ("streamChunkNodes", 100.0, 20000.0),
            ("streamMoveThreshold", 0.0, 100.0),
            ("streamAckTimeoutMs", 20.0, 10000.0),
        ];
        for (path, low, high) in before {
            let field = PHYSICS_FIELDS.iter().find(|f| f.path == path);
            let (from, to) = field.expect(path).accepts;
            assert!(from <= low && to >= high, "{path}: {from}..={to}");
        }
    }

    #[test]
    fn a_stored_value_beyond_a_slider_of_an_unbounded_field_stays_acceptable() {
        for (path, v) in [
            ("restLength", 900.0),
            ("dagLevelDistance", 640.0),
            ("planeSpacing", 1500.0),
            ("scalingRatio", 250.0),
        ] {
            assert!(
                out_of_range(&with(path, v), None).is_empty(),
                "{path} = {v}"
            );
        }
    }

    /// Regenerate with `cargo test -p visionclaw-domain -- --ignored regenerate_physics_field_copies`.
    #[test]
    fn the_committed_copies_are_current() {
        for rel in COPIES {
            let have = std::fs::read_to_string(at(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
            assert_eq!(
                have,
                emitted(),
                "{rel} is stale: regenerate the physics field copies"
            );
        }
    }

    #[test]
    fn the_reference_page_quotes_the_tables_defaults() {
        let page = std::fs::read_to_string(at("docs/reference/physics-parameters.md")).unwrap();
        let mut quoted = 0;
        for f in PHYSICS_FIELDS {
            let key = format!("| `{}` |", f.path);
            // Bold in the reference tables, plain in the tuning table.
            let want = (f.get)(&PhysicsSettings::default()).to_string();
            let cells = [format!("**{want}**"), format!("| {want} |")];
            for line in page.lines().filter(|l| l.contains(&key)) {
                assert!(
                    cells.iter().any(|c| line.contains(c)),
                    "{} should say {want}: {line}",
                    f.path
                );
                quoted += 1;
            }
        }
        assert!(quoted > 25, "the page lists the settings");
    }

    #[test]
    #[ignore = "writes the committed JSON copies"]
    fn regenerate_physics_field_copies() {
        for rel in COPIES {
            std::fs::write(at(rel), emitted()).unwrap();
        }
    }
}
