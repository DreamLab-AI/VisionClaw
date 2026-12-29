//! The switch of the co-analysis experiment on a whole application state (ADR-2279): off and in
//! production there is no state for the routes and no store file, and in production one fixed
//! line says so.
//!
//! One test, in its own binary: it sets the environment and the process's logger.

use std::sync::{Arc, Mutex};

use visionclaw_server::adapters::sqlite_candidate_repository::CANDIDATES_DB;
use visionclaw_server::app_state::AppState;
use visionclaw_server::config::co_analysis::{Switch, CO_ANALYSIS_ENV, IGNORED_IN_PRODUCTION};
use visionclaw_server::config::security_profile::SECURITY_PROFILE_ENV;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::handlers::candidate_handler::CoAnalysis;
use visionclaw_server::handlers::presence_handler::new_room_registry;
use visionclaw_server::services::corpus_source::LocalDirectorySource;
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};
use visionclaw_server::services::room_admission::PresenceRoomSettings;

/// Every line that is about the switch.
struct Heard(Mutex<Vec<String>>);

static HEARD: Heard = Heard(Mutex::new(Vec::new()));

impl log::Log for Heard {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        let line = record.args().to_string();
        if line.contains(CO_ANALYSIS_ENV) {
            self.0.lock().unwrap().push(line);
        }
    }
    fn flush(&self) {}
}

/// Start with these variables. Whether the routes would be mounted, and what was logged.
async fn start(dir: &std::path::Path, set: &[(&str, &str)]) -> (Switch, bool, Vec<String>) {
    for name in [CO_ANALYSIS_ENV, SECURITY_PROFILE_ENV, "APP_ENV", "NODE_ENV"] {
        std::env::remove_var(name);
    }
    std::env::set_var("DATA_DIR", dir);
    for (name, value) in set {
        std::env::set_var(name, value);
    }
    let settings = AppFullSettings::default();
    let shared = Arc::new(tokio::sync::RwLock::new(settings.clone()));
    let github = GitHubClient::new(GitHubConfig::disabled(), shared).await;
    let github = Arc::new(github.unwrap());
    let content = Arc::new(ContentAPI::new(github.clone()));
    let state = AppState::new(settings, github, content, None, None, None, "s".into()).await;
    let state = state.expect("application state");
    let corpus = Arc::new(LocalDirectorySource::new(dir, vec!["knowledge".into()]));
    let rooms = PresenceRoomSettings::from_values(None, None, None);
    let mounted = CoAnalysis::if_on(&state, corpus, None, rooms, new_room_registry()).is_some();
    let heard = std::mem::take(&mut *HEARD.0.lock().unwrap());
    (state.co_analysis, mounted, heard)
}

#[actix_web::test]
async fn it_is_off_unless_switched_on_and_always_off_in_production() {
    visionclaw_gpu::test_device::hide_unless_asked_for("co_analysis_flag");
    log::set_logger(&HEARD).unwrap();
    log::set_max_level(log::LevelFilter::Info);
    std::env::set_var("ELEVATION_ACTOR_ENABLED", "0");
    std::env::remove_var("VISIONCLAW_DEV_MODE");
    let on = (CO_ANALYSIS_ENV, "1");
    let quiet = Vec::<String>::new();
    // Each in its own directory: the graph store of a state is not closed at once.
    let fresh = || tempfile::tempdir().unwrap();
    let has_store = |dir: &tempfile::TempDir| dir.path().join(CANDIDATES_DB).exists();

    let production = [
        ("NODE_ENV", "production"),
        (SECURITY_PROFILE_ENV, "demo-open"),
    ];
    let said = vec![IGNORED_IN_PRODUCTION.to_string()];
    for (set, switch, heard) in [
        (vec![], Switch::Off, &quiet),
        (vec![(CO_ANALYSIS_ENV, "maybe")], Switch::Off, &quiet),
        (vec![production[0]], Switch::Off, &quiet),
        (vec![production[1]], Switch::Off, &quiet),
        (vec![on, production[0]], Switch::IgnoredInProduction, &said),
        (vec![on, production[1]], Switch::IgnoredInProduction, &said),
    ] {
        let dir = fresh();
        let started = start(dir.path(), &set).await;
        assert_eq!(started, (switch, false, heard.clone()), "{set:?}");
        assert!(!has_store(&dir), "{set:?}");
    }

    let dir = fresh();
    let started = start(dir.path(), &[on]).await;
    assert_eq!(started, (Switch::On, true, quiet.clone()));
    assert!(has_store(&dir));

    // A store that was left behind is opened, and there is still no route.
    let later = fresh();
    let file = later.path().join(CANDIDATES_DB);
    let left = visionclaw_server::adapters::SqliteCandidateRepository::open(&file);
    drop(left.await.unwrap());
    let started = start(later.path(), &[]).await;
    assert_eq!(started, (Switch::Off, false, quiet));
}
