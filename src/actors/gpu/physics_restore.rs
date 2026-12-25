//! Give a ForceComputeActor the saved physics settings.
//!
//! A ForceComputeActor starts with compiled-in defaults. The saved settings
//! (the SQLite `physics` row that `GET/PUT /api/settings/physics` read and
//! write) reach it through two messages, because they span two concerns:
//! `UpdateSimulationParams` (the GPU `SimParams`) and `UpdateClusteringParams`
//! (community-detector settings that do not fit `SimParams`). Boot and every
//! supervisor restart use this one path, so a restarted actor runs with the
//! same settings as the one it replaced. (The position-stream settings are not
//! the compute actor's: the client coordinator loads them itself at start.)

use actix::Addr;
use log::{info, warn};

use super::force_compute_actor::ForceComputeActor;
use crate::actors::messages::{UpdateClusteringParams, UpdateSimulationParams};
use crate::config::PhysicsSettings;
use crate::ports::settings_repository::{SettingValue, SettingsRepository};

/// Storage key of the saved physics settings (shared with the settings routes).
pub const PHYSICS_SETTINGS_KEY: &str = "physics";

/// Storage key of the legacy quality-gate settings, which held the layout mode as a string.
const QUALITY_GATES_KEY: &str = "quality_gates";

/// ADR-2140: migrate the layout mode from `qualityGates.layoutMode` into a stored physics
/// document that does not yet have `layoutMode`. A document that already has the field is left
/// alone. All seven quality-gate strings map to their own [`LayoutMode`]; an unknown string is
/// logged and leaves the document without the field, so it loads as the default. Never fails.
/// Returns the mode written, if any.
///
/// [`LayoutMode`]: visionclaw_domain::types::layout::LayoutMode
pub fn migrate_layout_mode(
    physics: &mut serde_json::Value,
    quality_gates: Option<&serde_json::Value>,
) -> Option<visionclaw_domain::types::layout::LayoutMode> {
    use visionclaw_domain::types::layout::LayoutMode;
    let doc = physics.as_object_mut()?;
    if doc.contains_key("layoutMode") || doc.contains_key("layout_mode") {
        return None;
    }
    let name = quality_gates?.get("layoutMode")?.as_str()?;
    match LayoutMode::from_quality_gate_str(name) {
        Some(mode) => {
            doc.insert("layoutMode".into(), serde_json::to_value(mode).ok()?);
            info!("migrated qualityGates.layoutMode '{name}' into physics.layoutMode ({mode})");
            Some(mode)
        }
        None => {
            warn!("qualityGates.layoutMode '{name}' is not a layout mode; physics.layoutMode defaults to forceDirected");
            None
        }
    }
}

/// Storage key under which the quality-gate row is archived, unchanged, before its
/// `ontologyStrength` is migrated into the physics document (ADR-2192).
pub const QUALITY_GATES_ARCHIVE_KEY: &str = "quality_gates.archive.adr-2192";

/// ADR-2192: migrate the retired `qualityGates.ontologyStrength` into a stored physics document
/// that does not yet have `ontologyConstraintStrength`. The old value was applied (on each
/// quality-gate save) only while `qualityGates.ontologyPhysics` was true, so only then is it
/// carried over; otherwise the strength in force was the actor's 0.6, which is the new key's
/// default. A value outside 0..=1 or not finite is not carried over. Never fails. Returns the
/// strength written, if any.
pub fn migrate_ontology_strength(
    physics: &mut serde_json::Value,
    quality_gates: Option<&serde_json::Value>,
) -> Option<f32> {
    let doc = physics.as_object_mut()?;
    if doc.contains_key("ontologyConstraintStrength")
        || doc.contains_key("ontology_constraint_strength")
    {
        return None;
    }
    let gates = quality_gates?;
    if gates
        .get("ontologyPhysics")
        .and_then(serde_json::Value::as_bool)
        != Some(true)
    {
        return None;
    }
    let strength = gates.get("ontologyStrength")?.as_f64()? as f32;
    let (lo, hi) = super::physics_bounds::ONTOLOGY_CONSTRAINT_STRENGTH;
    if !strength.is_finite() || !(lo..=hi).contains(&strength) {
        warn!("qualityGates.ontologyStrength {strength} is out of range; not migrated");
        return None;
    }
    doc.insert(
        "ontologyConstraintStrength".into(),
        serde_json::json!(strength),
    );
    info!(
        "migrated qualityGates.ontologyStrength {strength} into physics.ontologyConstraintStrength"
    );
    Some(strength)
}

/// Archive `gates` (the quality-gate row, unchanged) under [`QUALITY_GATES_ARCHIVE_KEY`]
/// before a migration from it is persisted (ADR-2192). Writes once: an existing archive is
/// kept, so a later boot never overwrites the original. `Err` means nothing was archived and
/// the caller must not persist the migration.
pub async fn archive_quality_gates(
    repo: &dyn SettingsRepository,
    gates: serde_json::Value,
) -> Result<(), String> {
    if let Ok(Some(_)) = repo.get_setting(QUALITY_GATES_ARCHIVE_KEY).await {
        return Ok(());
    }
    repo.set_setting(
        QUALITY_GATES_ARCHIVE_KEY,
        SettingValue::Json(gates),
        Some("Quality gates before ADR-2192 moved ontologyStrength into physics"),
    )
    .await
    .map_err(|e| e.to_string())
}

/// The stored quality-gate settings document, if there is a readable one.
pub async fn load_quality_gates_json(repo: &dyn SettingsRepository) -> Option<serde_json::Value> {
    match repo.get_setting(QUALITY_GATES_KEY).await {
        Ok(Some(SettingValue::Json(json))) => Some(json),
        _ => None,
    }
}

/// Storage key under which a physics row that does not say what runs is archived, unchanged,
/// before it is replaced (ADR-2272). A second, different one gets `.2`, and so on.
pub const PHYSICS_ARCHIVE_KEY: &str = "physics.archive.adr-2272";

/// The settings the force actor's parameters do not decide: they reach the orchestrator, the
/// constraint actor, the detector or the position stream another way, and acted as stored even
/// while the force actor refused the rest.
const ACT_WITHOUT_THE_FORCE_ACTOR: &[&str] = &[
    "enabled",
    "autoPause",
    "autoBalanceIntervalMs",
    "autoBalanceConfig",
    "ontologyConstraintsEnabled",
    "ontologyConstraintStrength",
    "clusteringAlgorithm",
    "clusterCount",
    "clusteringResolution",
    "clusteringIterations",
    "initialNodeLimit",
    "streamChunkNodes",
    "streamMoveThreshold",
    "streamAckTimeoutMs",
];

/// The settings that act when `physics` is what is stored, and each one that differs, as
/// `restLength 0.0 -> 50.0`.
///
/// The force actor takes all of its parameters or none. With one it refuses (a rest length of 0,
/// say) it has always run on its built-in defaults, whatever else was stored. So all of them
/// become their defaults here, not that one alone: otherwise the others would begin to act and
/// change the picture. The community detector's settings become what the engine runs for them.
pub fn usable_physics(physics: PhysicsSettings) -> (PhysicsSettings, Vec<String>) {
    use super::physics_bounds::usable_detector;
    use crate::models::simulation_params::SimulationParams;

    let (algorithm, resolution, iterations) = usable_detector(
        &physics.clustering_algorithm,
        physics.clustering_resolution,
        physics.clustering_iterations,
    );
    let detector_runs = algorithm.eq_ignore_ascii_case(&physics.clustering_algorithm)
        && resolution == physics.clustering_resolution
        && iterations == physics.clustering_iterations;
    let refused = SimulationParams::from(&physics).validate().is_err();
    if detector_runs && !refused {
        return (physics, Vec::new());
    }

    let mut usable = physics.clone();
    if refused {
        usable = acting_while_refused(&physics);
    }
    usable.clustering_algorithm = algorithm.to_string();
    usable.clustering_resolution = resolution;
    usable.clustering_iterations = iterations;

    let doc = |p: &PhysicsSettings| serde_json::to_value(p).unwrap_or_default();
    let (old, new) = (doc(&physics), doc(&usable));
    let changed = old.as_object().into_iter().flatten();
    let changed = changed
        .filter(|(key, value)| new[key.as_str()] != **value)
        .map(|(key, value)| format!("{key} {value} -> {}", new[key.as_str()]))
        .collect();
    (usable, changed)
}

/// The defaults, with what acts whether or not the force actor takes its parameters.
fn acting_while_refused(physics: &PhysicsSettings) -> PhysicsSettings {
    let shipped = PhysicsSettings::default();
    let (Ok(stored), Ok(mut acting)) = (
        serde_json::to_value(physics),
        serde_json::to_value(&shipped),
    ) else {
        return shipped;
    };
    for key in ACT_WITHOUT_THE_FORCE_ACTOR {
        acting[*key] = stored[*key].clone();
    }
    serde_json::from_value(acting).unwrap_or(shipped)
}

/// What runs for a stored physics row.
struct Reading {
    physics: PhysicsSettings,
    /// The quality-gate strength was moved into it (ADR-2192), so that row is archived as well.
    strength_moved: bool,
    /// The stored document does not say what runs: a mode or strength was moved into it, or
    /// something in it cannot be run.
    differs: bool,
}

/// `None` when the row is no physics document.
fn read_row(row: &SettingValue, gates: Option<&serde_json::Value>) -> Option<Reading> {
    let SettingValue::Json(json) = row else {
        warn!("saved physics settings row is not JSON");
        return None;
    };
    let mut json = json.clone();
    let mode_moved = migrate_layout_mode(&mut json, gates).is_some();
    let strength_moved = migrate_ontology_strength(&mut json, gates).is_some();
    let physics = match serde_json::from_value(json) {
        Ok(physics) => physics,
        Err(e) => {
            warn!("saved physics settings are unreadable ({e})");
            return None;
        }
    };
    let (physics, changed) = usable_physics(physics);
    if !changed.is_empty() {
        warn!(
            "stored physics settings cannot be run; what acts instead: {}",
            changed.join(", ")
        );
    }
    Some(Reading {
        physics,
        strength_moved,
        differs: mode_moved || strength_moved || !changed.is_empty(),
    })
}

/// The physics settings to start with. When the stored row does not say what runs, it is
/// archived and then replaced, once, so that every reader of the store sees what the device runs
/// (ADR-2272). Without an archive nothing is replaced: the same is then worked out again at the
/// next start.
pub async fn physics_at_start(repo: &dyn SettingsRepository) -> PhysicsSettings {
    let row = match repo.get_setting(PHYSICS_SETTINGS_KEY).await {
        Ok(Some(row)) => row,
        Ok(None) => {
            info!("no stored physics settings; storing the defaults");
            let physics = PhysicsSettings::default();
            store_at_start(repo, &physics).await;
            return physics;
        }
        Err(e) => {
            warn!("could not read the stored physics settings ({e}); running the defaults, storing nothing");
            return PhysicsSettings::default();
        }
    };
    let gates = load_quality_gates_json(repo).await;
    let reading = read_row(&row, gates.as_ref());
    if let Some(Reading {
        physics,
        differs: false,
        ..
    }) = reading
    {
        return physics;
    }
    let archived = archive_rows(repo, row, gates, reading.as_ref()).await;
    let physics = reading.map(|r| r.physics).unwrap_or_default();
    match archived {
        Ok(key) => {
            warn!("the physics settings as they were are kept under '{key}'");
            store_at_start(repo, &physics).await;
        }
        Err(e) => {
            warn!("could not archive the stored physics settings ({e}); they stay as they are")
        }
    }
    physics
}

async fn store_at_start(repo: &dyn SettingsRepository, physics: &PhysicsSettings) {
    let why = "Physics simulation settings (boot seed, migration or repair)";
    let stored = match serde_json::to_value(physics) {
        Ok(json) => repo
            .set_setting(PHYSICS_SETTINGS_KEY, SettingValue::Json(json), Some(why))
            .await
            .map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    if let Err(e) = stored {
        warn!("could not store the physics settings at the start ({e})");
    }
}

/// To be called before the physics row is written over: when it still does not say what runs
/// (the start could not archive it), it is archived now. `Err`: it is not to be written over.
pub async fn keep_row_before_write(repo: &dyn SettingsRepository) -> Result<(), String> {
    let row = repo.get_setting(PHYSICS_SETTINGS_KEY).await;
    let Some(row) = row.map_err(|e| e.to_string())? else {
        return Ok(());
    };
    let gates = load_quality_gates_json(repo).await;
    let reading = read_row(&row, gates.as_ref());
    if reading.as_ref().is_some_and(|r| !r.differs) {
        return Ok(());
    }
    archive_rows(repo, row, gates, reading.as_ref())
        .await
        .map(|key| info!("the physics settings as they were are kept under '{key}'"))
}

/// Archive the physics row, after the quality-gate row when a strength was moved out of that.
async fn archive_rows(
    repo: &dyn SettingsRepository,
    row: SettingValue,
    gates: Option<serde_json::Value>,
    reading: Option<&Reading>,
) -> Result<String, String> {
    if let (true, Some(gates)) = (reading.is_some_and(|r| r.strength_moved), gates) {
        archive_quality_gates(repo, gates).await?;
    }
    archive_physics(repo, row).await
}

/// Keep `row` under the first archive key that is free or already holds it.
async fn archive_physics(
    repo: &dyn SettingsRepository,
    row: SettingValue,
) -> Result<String, String> {
    let mut n = 1;
    loop {
        let key = match n {
            1 => PHYSICS_ARCHIVE_KEY.to_string(),
            _ => format!("{PHYSICS_ARCHIVE_KEY}.{n}"),
        };
        match repo.get_setting(&key).await.map_err(|e| e.to_string())? {
            Some(kept) if kept == row => return Ok(key),
            Some(_) => n += 1,
            None => {
                let why = "Physics settings as stored before the server replaced them (ADR-2272)";
                repo.set_setting(&key, row, Some(why))
                    .await
                    .map_err(|e| e.to_string())?;
                return Ok(key);
            }
        }
    }
}

/// The saved physics settings, or `None` if there is no readable row (the
/// actor then keeps its defaults, which is what a fresh install has anyway).
pub async fn load_saved_physics(repo: &dyn SettingsRepository) -> Option<PhysicsSettings> {
    match repo.get_setting(PHYSICS_SETTINGS_KEY).await {
        Ok(Some(row)) => {
            let gates = load_quality_gates_json(repo).await;
            read_row(&row, gates.as_ref()).map(|r| r.physics)
        }
        Ok(None) => None,
        Err(e) => {
            warn!("could not read saved physics settings ({e}); keeping defaults");
            None
        }
    }
}

/// Send `physics` to `actor`: simulation params and clustering params.
pub fn push_physics(actor: &Addr<ForceComputeActor>, physics: &PhysicsSettings) {
    actor.do_send(UpdateSimulationParams {
        params: physics.into(),
    });
    actor.do_send(UpdateClusteringParams {
        algorithm: physics.clustering_algorithm.clone(),
        resolution: physics.clustering_resolution,
        iterations: physics.clustering_iterations,
    });
    info!(
        "Pushed saved physics to ForceComputeActor (spring_k={}, repel_k={})",
        physics.spring_k, physics.repel_k
    );
}

#[cfg(test)]
mod layout_migration_tests {
    use super::migrate_layout_mode;
    use crate::config::PhysicsSettings;
    use serde_json::json;
    use visionclaw_domain::types::layout::LayoutMode;

    fn stored() -> serde_json::Value {
        let mut doc = serde_json::to_value(PhysicsSettings::default()).unwrap();
        doc.as_object_mut().unwrap().remove("layoutMode");
        doc
    }

    #[test]
    fn all_seven_quality_gate_strings_migrate_and_load() {
        let cases = [
            ("force-directed", LayoutMode::ForceDirected),
            ("dag-topdown", LayoutMode::Hierarchical),
            ("dag-radial", LayoutMode::Radial),
            ("dag-leftright", LayoutMode::DagLeftRight),
            ("type-clustering", LayoutMode::TypeClustering),
            ("spectral", LayoutMode::Spectral),
            ("clustered", LayoutMode::Clustered),
        ];
        for (name, mode) in cases {
            let mut doc = stored();
            let gates = json!({ "layoutMode": name });
            assert_eq!(
                migrate_layout_mode(&mut doc, Some(&gates)),
                Some(mode),
                "{name}"
            );
            let loaded: PhysicsSettings = serde_json::from_value(doc).unwrap();
            assert_eq!(loaded.layout_mode, mode, "{name}");
        }
    }

    #[test]
    fn an_unknown_string_is_a_logged_default_not_a_failure() {
        let mut doc = stored();
        let gates = json!({ "layoutMode": "spiral-galaxy" });
        assert_eq!(migrate_layout_mode(&mut doc, Some(&gates)), None);
        let loaded: PhysicsSettings = serde_json::from_value(doc).unwrap();
        assert_eq!(loaded.layout_mode, LayoutMode::ForceDirected);
    }

    #[test]
    fn a_document_that_already_has_the_field_is_never_overwritten() {
        let mut doc = stored();
        doc["layoutMode"] = json!("radial");
        let gates = json!({ "layoutMode": "dag-leftright" });
        assert_eq!(migrate_layout_mode(&mut doc, Some(&gates)), None);
        let loaded: PhysicsSettings = serde_json::from_value(doc).unwrap();
        assert_eq!(loaded.layout_mode, LayoutMode::Radial);
    }

    #[test]
    fn no_quality_gates_or_a_non_object_document_changes_nothing() {
        let mut doc = stored();
        assert_eq!(migrate_layout_mode(&mut doc, None), None);
        assert!(doc.get("layoutMode").is_none());
        let mut not_object = json!(3);
        assert_eq!(
            migrate_layout_mode(&mut not_object, Some(&json!({"layoutMode": "spectral"}))),
            None
        );
    }
}

#[cfg(test)]
mod usable_physics_tests {
    use super::*;
    use crate::adapters::SqliteSettingsRepository;
    use crate::models::simulation_params::SimulationParams;
    use crate::settings::api::settings_routes::validate_for_gpu;
    use serde_json::{json, Value};

    /// A tuned document with a rest length the simulation refuses.
    fn refused() -> PhysicsSettings {
        PhysicsSettings {
            rest_length: 0.0,
            repel_k: 77.0,
            spring_k: 33.0,
            auto_balance: true,
            enabled: false,
            ontology_constraint_strength: 1.0,
            stream_chunk_nodes: 321,
            ..PhysicsSettings::default()
        }
    }

    /// The parameters a new force actor is left with after `sent`: it starts on the defaults and
    /// takes all or nothing.
    fn acting(sent: &PhysicsSettings) -> SimulationParams {
        let sent = SimulationParams::from(sent);
        match sent.validate() {
            Ok(()) => sent,
            Err(_) => SimulationParams::default(),
        }
    }

    #[test]
    fn the_repair_gives_exactly_what_acted() {
        let bad: [fn(&mut PhysicsSettings); 5] = [
            |p| p.rest_length = 0.0,
            |p| p.separation_radius = -1.0,
            |p| p.center_gravity_k = -2.0,
            |p| p.damping = 0.0,
            |p| p.semantic.dag.level_attraction = 50.0,
        ];
        for spoil in bad {
            let mut stored = PhysicsSettings {
                enabled: true,
                rest_length: 80.0,
                ..refused()
            };
            assert!(validate_for_gpu(&stored).is_ok());
            spoil(&mut stored);
            assert!(validate_for_gpu(&stored).is_err());

            let before = format!("{:?}", acting(&stored));
            let (usable, changed) = usable_physics(stored.clone());
            assert!(validate_for_gpu(&usable).is_ok());
            assert_eq!(format!("{:?}", acting(&usable)), before);
            assert!(!changed.is_empty());
            assert_eq!(usable_physics(usable).1, Vec::<String>::new(), "once");
        }
    }

    #[test]
    fn what_acts_without_the_force_actor_stays_as_stored() {
        let (usable, mut changed) = usable_physics(refused());
        changed.sort();
        assert!(!usable.enabled);
        assert_eq!(usable.ontology_constraint_strength, 1.0);
        assert_eq!(usable.stream_chunk_nodes, 321);
        assert_eq!((usable.repel_k, usable.spring_k), (120.0, 12.0));
        assert_eq!(
            changed,
            [
                "autoBalance true -> false",
                "repelK 77.0 -> 120.0",
                "restLength 0.0 -> 50.0",
                "springK 33.0 -> 12.0"
            ]
        );
    }

    /// The list names every setting that does not change the force actor's parameters, and
    /// besides those only what the orchestrator acts on by itself.
    #[test]
    fn the_list_of_what_acts_without_the_force_actor_is_complete() {
        let shipped = PhysicsSettings::default();
        let doc = serde_json::to_value(&shipped).unwrap();
        for (key, value) in doc.as_object().unwrap() {
            let other = match value {
                Value::Bool(b) => json!(!b),
                Value::Number(n) if n.is_u64() => json!(n.as_u64().unwrap() + 1),
                Value::Number(n) => json!(n.as_f64().unwrap() + 0.5),
                _ => continue,
            };
            let mut changed = doc.clone();
            changed[key] = other;
            let changed: PhysicsSettings = serde_json::from_value(changed).unwrap();
            let of = |p: &PhysicsSettings| format!("{:?}", SimulationParams::from(p));
            let elsewhere = of(&changed) == of(&shipped)
                || ["enabled", "autoBalanceIntervalMs"].contains(&key.as_str());
            assert_eq!(
                ACT_WITHOUT_THE_FORCE_ACTOR.contains(&key.as_str()),
                elsewhere,
                "{key}"
            );
        }
    }

    #[test]
    fn a_document_the_simulation_runs_is_returned_as_it_is() {
        let row = include_str!("test_fixtures/live_physics_settings.json");
        let live: PhysicsSettings = serde_json::from_str(row).unwrap();
        // Above its range, but run as stored until now.
        let above = PhysicsSettings {
            spring_k: 900.0,
            ..live.clone()
        };
        // A server's numbers that lay past the sliders of its day.
        let past_the_sliders = PhysicsSettings {
            rest_length: 221.57,
            max_force: 841.0,
            max_velocity: 419.0,
            repel_k: 135.26,
            bounds_size: 1600.0,
            dag_level_distance: 80.0,
            ..live.clone()
        };
        for stored in [live, above, past_the_sliders] {
            let (usable, changed) = usable_physics(stored.clone());
            assert!(changed.is_empty(), "{changed:?}");
            assert_eq!(
                serde_json::to_value(&usable).unwrap(),
                serde_json::to_value(&stored).unwrap()
            );
        }
    }

    /// The numbers at the width the settings have: reading JSON may miss an f64's last bit.
    fn narrow(value: Value) -> Value {
        match value {
            Value::Number(n) if n.is_f64() => json!(n.as_f64().unwrap() as f32),
            Value::Array(all) => all.into_iter().map(narrow).collect(),
            Value::Object(all) => all.into_iter().map(|(k, v)| (k, narrow(v))).collect(),
            other => other,
        }
    }

    async fn at(repo: &SqliteSettingsRepository, key: &str) -> Option<Value> {
        match repo.get_setting(key).await.unwrap() {
            Some(SettingValue::Json(v)) => Some(narrow(v)),
            Some(other) => panic!("{key} holds {other:?}"),
            None => None,
        }
    }

    /// The shipped document with these keys set, as [`at`] would read it.
    fn shipped_with(changes: Value) -> Value {
        let mut doc = serde_json::to_value(PhysicsSettings::default()).unwrap();
        for (key, value) in changes.as_object().unwrap() {
            doc[key] = value.clone();
        }
        narrow(doc)
    }

    async fn put(repo: &SqliteSettingsRepository, key: &str, value: Value) {
        repo.set_setting(key, SettingValue::Json(value), None)
            .await
            .unwrap();
    }

    fn second_archive() -> String {
        format!("{PHYSICS_ARCHIVE_KEY}.2")
    }

    #[tokio::test]
    async fn the_start_stores_what_runs_and_keeps_the_row_as_it_was() {
        let repo = SqliteSettingsRepository::open(std::path::Path::new(":memory:"))
            .await
            .expect("repo");
        // Nothing stored: the defaults are, and nothing is archived. A sound row stays.
        for _ in 0..2 {
            physics_at_start(&repo).await;
            assert_eq!(at(&repo, "physics").await, Some(shipped_with(json!({}))));
        }
        let mut sparse = shipped_with(json!({ "repelK": 77.0 }));
        sparse.as_object_mut().unwrap().remove("boundsSize");
        put(&repo, "physics", sparse.clone()).await;
        assert_eq!(physics_at_start(&repo).await.repel_k, 77.0);
        assert_eq!(at(&repo, "physics").await, Some(sparse));
        assert_eq!(at(&repo, PHYSICS_ARCHIVE_KEY).await, None);

        // A refused one is replaced by what runs; its archive is the row itself, with what the
        // settings type does not know.
        let row = shipped_with(json!({
            "restLength": 0.0, "repelK": 77.0, "clusterCount": 9, "fromAnOldServer": 7
        }));
        for _ in 0..2 {
            put(&repo, "physics", row.clone()).await;
            let runs = physics_at_start(&repo).await;
            assert_eq!((runs.rest_length, runs.repel_k), (50.0, 120.0));
            assert_eq!(runs.cluster_count, 9, "it acted all along");
            let stored = shipped_with(json!({ "clusterCount": 9 }));
            assert_eq!(at(&repo, "physics").await, Some(stored));
        }
        assert_eq!(at(&repo, PHYSICS_ARCHIVE_KEY).await, Some(row.clone()));
        assert_eq!(at(&repo, &second_archive()).await, None);

        // Another one later does not overwrite the first; one that cannot be read is kept too.
        let unreadable = json!({ "repelK": "much" });
        put(&repo, "physics", unreadable.clone()).await;
        physics_at_start(&repo).await;
        assert_eq!(at(&repo, PHYSICS_ARCHIVE_KEY).await, Some(row));
        assert_eq!(at(&repo, &second_archive()).await, Some(unreadable));
    }

    /// Every way a row can come to be replaced, on a store that takes no archive.
    #[tokio::test]
    async fn without_an_archive_nothing_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let sound = shipped_with(json!({}));
        let without = |key: &str| {
            let mut doc = sound.clone();
            doc.as_object_mut().unwrap().remove(key);
            doc
        };
        let gates = json!({
            "layoutMode": "dag-radial", "ontologyPhysics": true, "ontologyStrength": 0.25
        });
        for (n, row) in [
            without("layoutMode"),
            without("ontologyConstraintStrength"),
            shipped_with(json!({ "restLength": 0.0 })),
            json!({ "repelK": "much" }),
        ]
        .into_iter()
        .enumerate()
        {
            let file = dir.path().join(format!("{n}.db"));
            let repo = SqliteSettingsRepository::open(&file).await.expect("repo");
            put(&repo, "quality_gates", gates.clone()).await;
            put(&repo, "physics", row.clone()).await;
            let db = rusqlite::Connection::open(&file).unwrap();
            db.execute_batch(
                "CREATE TRIGGER full BEFORE INSERT ON settings WHEN NEW.key LIKE '%archive%' \
                 BEGIN SELECT RAISE(ABORT, 'full'); END",
            )
            .unwrap();

            physics_at_start(&repo).await;
            assert_eq!(at(&repo, "physics").await, Some(row.clone()), "start {n}");
            assert!(keep_row_before_write(&repo).await.is_err(), "write {n}");

            // Room again: the first write keeps the row, and after it there is nothing to keep.
            db.execute_batch("DROP TRIGGER full").unwrap();
            keep_row_before_write(&repo).await.unwrap();
            assert_eq!(at(&repo, PHYSICS_ARCHIVE_KEY).await, Some(row), "{n}");
            put(&repo, "physics", sound.clone()).await;
            keep_row_before_write(&repo).await.unwrap();
            assert_eq!(at(&repo, &second_archive()).await, None, "{n}");
        }
    }

    /// Both routes that write the physics row ask first, before anything is changed.
    #[test]
    fn a_write_keeps_the_row_before_it_changes_anything() {
        let routes = include_str!("../../settings/api/settings_routes.rs");
        for (name, first_change) in [
            ("async fn apply_physics_patch(", ".send(UpdateSettings {"),
            (
                "pub async fn reset_layout(",
                "apply_ontology_constraint_policy(",
            ),
        ] {
            let from = routes.find(name).unwrap();
            let body = &routes[from..from + routes[from..].find("\n}\n").unwrap()];
            let kept = body.find("keep_row_before_write(").expect(name);
            assert!(kept < body.find(first_change).unwrap(), "{name}");
        }
        let start = include_str!("../../app_state.rs");
        assert!(start.contains("physics_restore::physics_at_start("));
        assert!(
            !start.contains("\"physics\""),
            "the start writes the row in one place"
        );
    }
}

/// ADR-2192: a stored physics row written before the ontology-constraint policy keys existed
/// must still load at boot (a row that fails to deserialise is replaced by defaults, wiping the
/// operator's tuning), and must load today's policy: constraints on at 0.6.
#[cfg(test)]
mod policy_key_compat_tests {
    use crate::actors::messages::SetOntologyConstraintPolicy;
    use crate::config::PhysicsSettings;

    #[test]
    fn live_physics_row_without_the_policy_keys_loads_todays_policy() {
        let row: serde_json::Value =
            serde_json::from_str(include_str!("test_fixtures/live_physics_settings.json"))
                .expect("fixture is JSON");
        assert!(row.get("ontologyConstraintsEnabled").is_none());
        assert!(row.get("ontologyConstraintStrength").is_none());
        let loaded: PhysicsSettings =
            serde_json::from_value(row.clone()).expect("the captured live row still loads");
        assert_eq!(
            SetOntologyConstraintPolicy::from_physics(&loaded),
            SetOntologyConstraintPolicy {
                enabled: true,
                strength: 0.6
            }
        );
        // The operator's own tuning in the row is kept, not replaced by defaults.
        assert_eq!(
            loaded.repel_k,
            row["repelK"].as_f64().expect("repelK is a number") as f32,
            "stored repelK survives (compared at the stored f32 width)"
        );
        assert!(crate::settings::api::settings_routes::validate_physics_settings(&loaded).is_ok());
    }
}

/// ADR-2192: the retired quality-gate strength moves into the stored physics key, once, and
/// only when it was in force.
#[cfg(test)]
mod ontology_strength_migration_tests {
    use super::migrate_ontology_strength;
    use serde_json::json;

    #[test]
    fn an_in_force_strength_moves_into_a_document_without_the_key() {
        // The captured live row, which predates the key.
        let mut doc: serde_json::Value =
            serde_json::from_str(include_str!("test_fixtures/live_physics_settings.json")).unwrap();
        let gates = json!({ "ontologyPhysics": true, "ontologyStrength": 0.25 });
        assert_eq!(
            migrate_ontology_strength(&mut doc, Some(&gates)),
            Some(0.25)
        );
        assert_eq!(doc["ontologyConstraintStrength"], json!(0.25_f32));
        let loaded: crate::config::PhysicsSettings = serde_json::from_value(doc.clone()).unwrap();
        assert_eq!(loaded.ontology_constraint_strength, 0.25);
        // Once: a document that has the key is left alone.
        let other = json!({ "ontologyPhysics": true, "ontologyStrength": 0.9 });
        assert_eq!(migrate_ontology_strength(&mut doc, Some(&other)), None);
        assert_eq!(doc["ontologyConstraintStrength"], json!(0.25_f32));
    }

    #[test]
    fn a_strength_that_was_never_in_force_or_is_out_of_range_is_not_moved() {
        for gates in [
            json!({ "ontologyPhysics": false, "ontologyStrength": 0.25 }),
            json!({ "ontologyStrength": 0.25 }),
            json!({ "ontologyPhysics": true, "ontologyStrength": 1.5 }),
            json!({ "ontologyPhysics": true }),
        ] {
            let mut doc = json!({});
            assert_eq!(
                migrate_ontology_strength(&mut doc, Some(&gates)),
                None,
                "{gates}"
            );
            assert!(doc.get("ontologyConstraintStrength").is_none());
        }
        let mut doc = json!({});
        assert_eq!(migrate_ontology_strength(&mut doc, None), None);
    }

    #[tokio::test]
    async fn the_quality_gate_row_is_archived_once_and_never_overwritten() {
        use super::{archive_quality_gates, QUALITY_GATES_ARCHIVE_KEY};
        use crate::ports::settings_repository::{SettingValue, SettingsRepository};
        let repo =
            crate::adapters::SqliteSettingsRepository::open(std::path::Path::new(":memory:"))
                .await
                .expect("repo");
        let original = json!({ "ontologyPhysics": true, "ontologyStrength": 0.25 });
        archive_quality_gates(&repo, original.clone())
            .await
            .unwrap();
        archive_quality_gates(&repo, json!({ "later": true }))
            .await
            .unwrap();
        match repo.get_setting(QUALITY_GATES_ARCHIVE_KEY).await.unwrap() {
            Some(SettingValue::Json(v)) => assert_eq!(v, original),
            other => panic!("archive missing: {other:?}"),
        }
    }
}
