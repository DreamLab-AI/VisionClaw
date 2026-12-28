//! The order a physics write is made in: the store, then the settings actor, then the engine.
//! A failure at any step puts back what the earlier steps took, so the three agree and nobody is
//! told that something is saved, or in effect, when it is not.

use actix::{Addr, Recipient};
use async_trait::async_trait;
use log::error;

use super::settings_routes::PhysicsPatchError;
use crate::actors::messages::{GetSettings, UpdateSettings, UpdateSimulationParams};
use crate::actors::OptimizedSettingsActor;
use crate::adapters::SqliteSettingsRepository;
use crate::config::{PhysicsSettings, RenderingSettings};
use crate::ports::settings_repository::{SettingValue, SettingsRepository};
use visionclaw_domain::types::layout::LayoutMode;

/// Held from reading the physics until they are written, or put back: of two writes at once, one
/// would build on values that the other then takes back. Whoever puts the whole document back into
/// the settings actor holds it too, since the physics are part of that document.
pub(crate) async fn one_write_at_a_time() -> tokio::sync::MutexGuard<'static, ()> {
    static WRITING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    WRITING.lock().await
}

/// The three places a physics write lands.
#[async_trait]
pub(crate) trait PhysicsSinks: Sync {
    /// Write the stored document.
    async fn save(&self, physics: &PhysicsSettings) -> Result<(), String>;
    /// Give it to the settings actor, which the next write builds on.
    async fn hold(&self, physics: &PhysicsSettings) -> Result<(), String>;
    /// Put it into effect. The error says why the engine would not.
    async fn run(&self, physics: &PhysicsSettings) -> Result<(), String>;
}

const STILL_PARTLY: &str = "and it did not take the previous values back: what it runs may differ \
     from the saved settings until a later change reaches it";

const STILL_HELD: &str =
    "and the settings service did not take the previous values back: the next \
     change may build on the refused ones";

const NOT_PUT_BACK: &str =
    "and the saved settings could not be put back: they will apply at the next start";

/// Move all three from `previous` to `next`, or leave all three at `previous`. The error is fit to
/// answer a caller with: it names no path, and the server log has the cause of a failed save.
pub(crate) async fn commit_physics<S: PhysicsSinks>(
    sinks: &S,
    previous: &PhysicsSettings,
    next: &PhysicsSettings,
) -> Result<(), String> {
    if let Err(e) = sinks.save(next).await {
        error!("Physics settings not saved: {e}");
        return Err("Nothing was changed: the physics settings could not be saved".to_string());
    }
    let mut left = Vec::new();
    let why = match sinks.hold(next).await {
        Err(e) => {
            error!("Settings actor did not take the physics settings: {e}");
            "the settings service did not take the physics settings".to_string()
        }
        Ok(()) => match sinks.run(next).await {
            Ok(()) => return Ok(()),
            Err(e) => {
                // The engine may have taken part of the update before it refused.
                if let Err(e) = sinks.run(previous).await {
                    error!("The force engine did not take the previous physics back: {e}");
                    left.push(STILL_PARTLY);
                }
                format!("the GPU refused the physics update: {e}")
            }
        },
    };
    // Also when it did not answer: it may have taken the new values all the same.
    if let Err(e) = sinks.hold(previous).await {
        error!("Settings actor did not take the previous physics back: {e}");
        left.push(STILL_HELD);
    }
    if let Err(e) = sinks.save(previous).await {
        error!("Previous physics settings not put back in the store: {e}");
        left.push(NOT_PUT_BACK);
    }
    Err(if left.is_empty() {
        format!("Nothing was changed: {why}")
    } else {
        format!("The update failed, {why}, {}", left.join(", "))
    })
}

/// A layout reset: commit the canonical physics, `tell` everything else that follows them, then
/// give the nodes new positions. Neither is called unless the physics was committed, and `tell`
/// comes first because the new values stay in effect when `scatter` fails.
pub(crate) async fn reset_physics<S, T, TFut, F, Fut>(
    sinks: &S,
    previous: &PhysicsSettings,
    reset: &PhysicsSettings,
    tell: T,
    scatter: F,
) -> Result<(), String>
where
    S: PhysicsSinks,
    T: FnOnce() -> TFut,
    TFut: std::future::Future<Output = ()>,
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    commit_physics(sinks, previous, reset).await?;
    tell().await;
    scatter().await.map_err(|e| {
        format!(
            "The physics settings were reset and saved, but positions were not re-randomised: {e}"
        )
    })
}

/// The places a quality-gate write lands: its own stored row, the layout mode it may name (a
/// physics write of its own) and the engine.
#[async_trait]
pub(crate) trait GateSinks: Sync {
    type Gates: Sync;
    async fn save(&self, gates: &Self::Gates) -> Result<(), String>;
    async fn set_layout(&self, mode: LayoutMode) -> Result<(), PhysicsPatchError>;
    async fn run(&self, gates: &Self::Gates) -> Result<(), String>;
}

/// Move the gates from `previous` to `next`, and the layout mode with them when `layout` gives
/// (the mode now, the mode named). A step that fails puts back what the earlier ones took.
pub(crate) async fn commit_gates<S: GateSinks>(
    sinks: &S,
    previous: &S::Gates,
    next: &S::Gates,
    layout: Option<(LayoutMode, LayoutMode)>,
) -> Result<(), PhysicsPatchError> {
    if let Err(e) = sinks.save(next).await {
        error!("Quality gates not saved: {e}");
        return Err(PhysicsPatchError::Internal(
            "Nothing was changed: the quality gates could not be saved".to_string(),
        ));
    }
    let mut failed = None;
    if let Some((_, named)) = layout {
        failed = sinks.set_layout(named).await.err();
    }
    if failed.is_none() {
        if let Err(e) = sinks.run(next).await {
            let mut why = format!("Nothing was changed: the GPU refused the quality gates: {e}");
            if let Err(back) = sinks.run(previous).await {
                error!("The force engine did not take the previous quality gates back: {back}");
                why = format!("The GPU refused the quality gates: {e}, {STILL_PARTLY}");
            }
            if let Some((before, _)) = layout {
                if let Err(PhysicsPatchError::Internal(e) | PhysicsPatchError::BadRequest(e)) =
                    sinks.set_layout(before).await
                {
                    why = format!("The GPU refused the quality gates, and the layout mode was not put back: {e}");
                }
            }
            failed = Some(PhysicsPatchError::Internal(why));
        }
    }
    let Some(failed) = failed else {
        return Ok(());
    };
    if let Err(e) = sinks.save(previous).await {
        error!("Previous quality gates not put back in the store: {e}");
        return Err(PhysicsPatchError::Internal(format!(
            "The update failed {NOT_PUT_BACK}"
        )));
    }
    Err(failed)
}

/// Put `physics` into the settings actor's in-memory document.
pub(crate) async fn hold_physics(
    settings_addr: &Addr<OptimizedSettingsActor>,
    physics: &PhysicsSettings,
) -> Result<(), String> {
    let mut settings = settings_addr
        .send(GetSettings)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    settings.visualisation.graphs.knowledge.physics = physics.clone();
    settings_addr
        .send(UpdateSettings { settings })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Save the rendering settings and give them to the settings actor. The actor takes only whole
/// documents and does not write them to the store, so the row is saved here.
pub(crate) async fn commit_rendering(
    repo: &SqliteSettingsRepository,
    settings_addr: &Addr<OptimizedSettingsActor>,
    rendering: &RenderingSettings,
) -> Result<(), String> {
    let row = serde_json::to_value(rendering)
        .map_err(|e| format!("Failed to serialise rendering settings: {e}"))?;
    let _writing = one_write_at_a_time().await;
    let mut settings = settings_addr
        .send(GetSettings)
        .await
        .map_err(|e| format!("Actor communication error: {e}"))?
        .map_err(|e| format!("Failed to fetch current settings: {e}"))?;
    settings.visualisation.rendering = rendering.clone();
    repo.set_setting(
        crate::adapters::sqlite_settings_repository::RENDERING_ROW,
        SettingValue::Json(row),
        Some("Rendering settings (lighting, background, AA, shadows)"),
    )
    .await
    .map_err(|e| format!("Failed to persist rendering settings: {e}"))?;
    settings_addr
        .send(UpdateSettings { settings })
        .await
        .map_err(|e| format!("Actor communication error: {e}"))?
        .map_err(|e| format!("Failed to update rendering settings: {e}"))
}

/// The running server's store, settings actor and force engine.
pub(crate) struct LivePhysics<'a> {
    pub repo: &'a SqliteSettingsRepository,
    pub settings: &'a Addr<OptimizedSettingsActor>,
    /// `None` when there is no engine to give the parameters to.
    pub engine: Option<Recipient<UpdateSimulationParams>>,
}

#[async_trait]
impl PhysicsSinks for LivePhysics<'_> {
    async fn save(&self, physics: &PhysicsSettings) -> Result<(), String> {
        let json = serde_json::to_value(physics).map_err(|e| e.to_string())?;
        self.repo
            .set_setting(
                "physics",
                SettingValue::Json(json),
                Some("Physics simulation settings"),
            )
            .await
            .map_err(|e| e.to_string())
    }

    async fn hold(&self, physics: &PhysicsSettings) -> Result<(), String> {
        hold_physics(self.settings, physics).await
    }

    async fn run(&self, physics: &PhysicsSettings) -> Result<(), String> {
        let Some(engine) = &self.engine else {
            error!("No force engine: the new physics does not reach the GPU");
            return Ok(());
        };
        let update = UpdateSimulationParams {
            params: physics.into(),
        };
        engine
            .send(update)
            .await
            .map_err(|_| "the force engine did not answer".to_string())?
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A store, a settings actor and an engine that hold a repulsion each, and fail on demand.
    pub(crate) struct Fake {
        pub store: Mutex<f32>,
        pub held: Mutex<f32>,
        pub engine: Mutex<f32>,
        pub store_fails: bool,
        pub engine_refuses: Option<f32>,
    }

    impl Fake {
        pub(crate) fn at(repel_k: f32) -> Self {
            Self {
                store: Mutex::new(repel_k),
                held: Mutex::new(repel_k),
                engine: Mutex::new(repel_k),
                store_fails: false,
                engine_refuses: None,
            }
        }

        pub(crate) fn values(&self) -> [f32; 3] {
            [&self.store, &self.held, &self.engine].map(|v| *v.lock().unwrap())
        }
    }

    #[async_trait]
    impl PhysicsSinks for Fake {
        async fn save(&self, p: &PhysicsSettings) -> Result<(), String> {
            if self.store_fails {
                return Err("disk full at /somewhere/private".to_string());
            }
            *self.store.lock().unwrap() = p.repel_k;
            Ok(())
        }
        async fn hold(&self, p: &PhysicsSettings) -> Result<(), String> {
            *self.held.lock().unwrap() = p.repel_k;
            Ok(())
        }
        async fn run(&self, p: &PhysicsSettings) -> Result<(), String> {
            if self.engine_refuses == Some(p.repel_k) {
                return Err("no".to_string());
            }
            *self.engine.lock().unwrap() = p.repel_k;
            Ok(())
        }
    }

    fn physics(repel_k: f32) -> PhysicsSettings {
        PhysicsSettings {
            repel_k,
            ..PhysicsSettings::default()
        }
    }

    #[tokio::test]
    async fn a_failed_save_changes_nothing_and_names_no_path() {
        let fake = Fake {
            store_fails: true,
            ..Fake::at(1.0)
        };
        let why = commit_physics(&fake, &physics(1.0), &physics(2.0))
            .await
            .expect_err("an unsaved write is not a success");
        assert_eq!(fake.values(), [1.0; 3]);
        assert!(!why.contains('/'), "{why}");
    }

    #[tokio::test]
    async fn a_refused_update_is_saved_nowhere() {
        let fake = Fake {
            engine_refuses: Some(2.0),
            ..Fake::at(1.0)
        };
        commit_physics(&fake, &physics(1.0), &physics(2.0))
            .await
            .expect_err("refused");
        assert_eq!(fake.values(), [1.0; 3]);
    }

    #[tokio::test]
    async fn a_reset_that_is_not_committed_moves_no_node() {
        for fake in [
            Fake {
                store_fails: true,
                ..Fake::at(1.0)
            },
            Fake {
                engine_refuses: Some(2.0),
                ..Fake::at(1.0)
            },
        ] {
            let (mut told, mut scattered) = (false, false);
            reset_physics(
                &fake,
                &physics(1.0),
                &physics(2.0),
                || {
                    told = true;
                    async {}
                },
                || {
                    scattered = true;
                    async { Ok(()) }
                },
            )
            .await
            .expect_err("not committed");
            assert!(!told && !scattered);
            assert_eq!(fake.values(), [1.0; 3]);
        }
    }

    #[tokio::test]
    async fn a_reset_whose_positions_were_refused_does_not_report_success() {
        let fake = Fake::at(1.0);
        let told = std::cell::Cell::new(false);
        let why = reset_physics(
            &fake,
            &physics(1.0),
            &physics(2.0),
            || async { told.set(true) },
            || async { Err("no nodes".to_string()) },
        )
        .await
        .expect_err("positions were not re-randomised");
        assert!(why.contains("no nodes"), "{why}");
        assert!(told.get(), "the new physics is in effect, so it is told");
        assert_eq!(fake.values(), [2.0; 3]);
    }

    /// Gates are a number here: the store's row, the layout mode and the engine's value.
    struct Gates {
        store: Mutex<u8>,
        layout: Mutex<LayoutMode>,
        engine: Mutex<u8>,
        store_fails: bool,
        engine_refuses: bool,
        layout_fails: bool,
    }

    #[async_trait]
    impl GateSinks for Gates {
        type Gates = u8;
        async fn save(&self, gates: &u8) -> Result<(), String> {
            if self.store_fails {
                return Err("disk full".to_string());
            }
            *self.store.lock().unwrap() = *gates;
            Ok(())
        }
        async fn set_layout(&self, mode: LayoutMode) -> Result<(), PhysicsPatchError> {
            if self.layout_fails {
                return Err(PhysicsPatchError::Internal("no".to_string()));
            }
            *self.layout.lock().unwrap() = mode;
            Ok(())
        }
        async fn run(&self, gates: &u8) -> Result<(), String> {
            if self.engine_refuses && *gates == 2 {
                return Err("no".to_string());
            }
            *self.engine.lock().unwrap() = *gates;
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_quality_gate_write_that_fails_at_any_step_changes_nothing() {
        for failing in ["store", "layout", "engine"] {
            let sinks = Gates {
                store: Mutex::new(1),
                layout: Mutex::new(LayoutMode::default()),
                engine: Mutex::new(1),
                store_fails: failing == "store",
                layout_fails: failing == "layout",
                engine_refuses: failing == "engine",
            };
            let layout = Some((LayoutMode::default(), LayoutMode::Radial));
            commit_gates(&sinks, &1, &2, layout)
                .await
                .expect_err(failing);
            assert_eq!(*sinks.store.lock().unwrap(), 1, "{failing}");
            assert_eq!(*sinks.engine.lock().unwrap(), 1, "{failing}");
            assert_eq!(
                *sinks.layout.lock().unwrap(),
                LayoutMode::default(),
                "{failing}"
            );
        }
    }

    #[tokio::test]
    async fn an_engine_that_refuses_the_way_back_too_is_not_reported_as_unchanged() {
        struct RefusesAll(Fake);
        #[async_trait]
        impl PhysicsSinks for RefusesAll {
            async fn save(&self, p: &PhysicsSettings) -> Result<(), String> {
                self.0.save(p).await
            }
            async fn hold(&self, p: &PhysicsSettings) -> Result<(), String> {
                self.0.hold(p).await
            }
            async fn run(&self, _: &PhysicsSettings) -> Result<(), String> {
                Err("no".to_string())
            }
        }
        let sinks = RefusesAll(Fake::at(1.0));
        let why = commit_physics(&sinks, &physics(1.0), &physics(2.0))
            .await
            .expect_err("refused");
        assert!(!why.contains("Nothing was changed"), "{why}");
        assert!(
            why.contains("did not take the previous values back"),
            "{why}"
        );
        assert_eq!(sinks.0.values(), [1.0; 3]);
    }

    #[tokio::test]
    async fn a_settings_actor_that_keeps_the_refused_values_is_not_reported_as_unchanged() {
        /// Takes the new values, fails to say so when `answers` is false, and no others after them.
        struct Keeps(Fake, bool);
        #[async_trait]
        impl PhysicsSinks for Keeps {
            async fn save(&self, p: &PhysicsSettings) -> Result<(), String> {
                self.0.save(p).await
            }
            async fn hold(&self, p: &PhysicsSettings) -> Result<(), String> {
                if p.repel_k == 1.0 {
                    return Err("mailbox closed".to_string());
                }
                self.0.hold(p).await?;
                self.1.then_some(()).ok_or("no answer".to_string())
            }
            async fn run(&self, p: &PhysicsSettings) -> Result<(), String> {
                self.0.run(p).await
            }
        }
        for answers in [true, false] {
            let fake = Fake {
                engine_refuses: Some(2.0),
                ..Fake::at(1.0)
            };
            let sinks = Keeps(fake, answers);
            let why = commit_physics(&sinks, &physics(1.0), &physics(2.0))
                .await
                .expect_err("refused");
            assert!(!why.contains("Nothing was changed"), "{why}");
            assert!(why.contains("settings service did not take"), "{why}");
            assert_eq!(*sinks.0.store.lock().unwrap(), 1.0);
        }
    }

    #[tokio::test]
    async fn a_write_waits_for_the_one_before_it() {
        let first = one_write_at_a_time().await;
        let second = tokio::spawn(async { drop(one_write_at_a_time().await) });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!second.is_finished());
        drop(first);
        second.await.unwrap();
    }

    /// The rendering is saved as part of the whole document, physics included.
    #[actix_web::test]
    async fn a_rendering_save_keeps_the_physics_written_meanwhile() {
        use actix::Actor;

        let repo = std::sync::Arc::new(
            SqliteSettingsRepository::open(std::path::Path::new(":memory:"))
                .await
                .expect("open in-memory repo"),
        );
        let settings = OptimizedSettingsActor::new(repo.clone())
            .expect("settings actor")
            .start();
        let held = || async {
            settings
                .send(GetSettings)
                .await
                .unwrap()
                .unwrap()
                .visualisation
        };
        let mut rendering = held().await.rendering;
        rendering.ambient_light_intensity += 0.25;

        // A physics write is under way when the rendering save arrives.
        let writing = one_write_at_a_time().await;
        let save = actix_web::rt::spawn({
            let (repo, settings, rendering) = (repo.clone(), settings.clone(), rendering.clone());
            async move { commit_rendering(&repo, &settings, &rendering).await }
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!save.is_finished(), "it did not wait for the physics write");
        hold_physics(&settings, &physics(13.5)).await.unwrap();
        drop(writing);
        save.await.unwrap().unwrap();

        let now = held().await;
        assert_eq!(now.graphs.knowledge.physics.repel_k, 13.5);
        assert_eq!(
            now.rendering.ambient_light_intensity,
            rendering.ambient_light_intensity
        );
    }

    /// With the real store, settings actor and force actor, which refuses a negative repulsion.
    #[actix_web::test]
    async fn the_force_actors_refusal_reaches_none_of_the_three() {
        use actix::Actor;

        let repo = std::sync::Arc::new(
            SqliteSettingsRepository::open(std::path::Path::new(":memory:"))
                .await
                .expect("open in-memory repo"),
        );
        let settings = OptimizedSettingsActor::new(repo.clone())
            .expect("settings actor")
            .start();
        let engine = crate::actors::gpu::ForceComputeActor::headless().start();
        let previous = settings
            .send(GetSettings)
            .await
            .unwrap()
            .unwrap()
            .visualisation
            .graphs
            .knowledge
            .physics;
        let sinks = LivePhysics {
            repo: &repo,
            settings: &settings,
            engine: Some(engine.recipient()),
        };
        let refused = PhysicsSettings {
            repel_k: -1.0,
            ..previous.clone()
        };

        commit_physics(&sinks, &previous, &refused)
            .await
            .expect_err("a negative repulsion is refused");

        let held = settings.send(GetSettings).await.unwrap().unwrap();
        assert_eq!(
            held.visualisation.graphs.knowledge.physics.repel_k,
            previous.repel_k
        );
        let stored = crate::actors::gpu::physics_restore::load_saved_physics(&*repo)
            .await
            .expect("stored");
        assert_eq!(stored.repel_k, previous.repel_k);
    }
}
