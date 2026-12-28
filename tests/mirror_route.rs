//! `GET /api/files/get_content/{filename}` through the route itself: the loaded
//! graph and the sync record decide, not the copy.

use std::sync::{Arc, Mutex};

use actix_web::{test, web, App};
use sha1::{Digest, Sha1};
use visionclaw_server::actors::messages::{GetGraphData, ReloadGraphFromDatabase};
use visionclaw_server::app_state::AppState;
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_source::{CorpusPage, CorpusSource, SourceDescriptor};
use visionclaw_server::services::file_service::MARKDOWN_DIR;
use visionclaw_server::services::github::{ContentAPI, GitHubClient, GitHubConfig};
use visionclaw_server::services::github_sync_service::GitHubSyncService;
use visionclaw_server::services::markdown_mirror::MirrorPaths;

const PRIVATE: &str = "---\npublic: false\n---\n\nHeld back.\n";
const PUBLIC: &str = "---\npublic: true\n---\n\nShown.\n";

/// One page, `knowledge/Page.md`.
struct OnePage {
    bases: Vec<String>,
    text: Mutex<String>,
}

#[async_trait::async_trait]
impl CorpusSource for OnePage {
    fn describe(&self) -> SourceDescriptor {
        SourceDescriptor {
            kind: "github",
            location: "synthetic/corpus@main".into(),
            base_paths: self.bases.clone(),
        }
    }
    fn base_paths(&self) -> &[String] {
        &self.bases
    }
    async fn list_pages(&self) -> Result<Vec<CorpusPage>, String> {
        let text = self.text.lock().unwrap();
        Ok(vec![CorpusPage {
            name: "Page.md".into(),
            path: "knowledge/Page.md".into(),
            change_marker: format!(
                "{:x}",
                Sha1::digest(format!("blob {}\0{}", text.len(), *text))
            ),
            size: text.len() as u64,
            fetch_ref: "knowledge/Page.md".into(),
        }])
    }
    async fn list_pages_under(&self, _: &str) -> Result<Vec<CorpusPage>, String> {
        Err("no such folder".into())
    }
    async fn fetch_page(&self, _: &CorpusPage) -> Result<String, String> {
        Ok(self.text.lock().unwrap().clone())
    }
}

#[actix_web::test]
async fn the_route_serves_a_page_only_while_the_graph_shows_it() {
    let data = tempfile::tempdir().unwrap();
    visionclaw_gpu::test_device::hide_unless_asked_for("mirror_route");
    std::env::set_var("DATA_DIR", data.path());
    std::env::set_var("ELEVATION_ACTOR_ENABLED", "0");
    for var in ["VAULT_BASE_PATHS"] {
        std::env::remove_var(var);
    }
    // The state starts a sync of its own, of this vault.
    let vault = data.path().join("vault");
    std::fs::create_dir_all(vault.join("knowledge/pages")).unwrap();
    std::fs::write(vault.join("knowledge/pages/Start.md"), PUBLIC).unwrap();
    std::env::set_var("CORPUS_SOURCE", "local");
    std::env::set_var("VAULT_ROOT", &vault);
    let shared = Arc::new(tokio::sync::RwLock::new(AppFullSettings::default()));
    let github = Arc::new(
        GitHubClient::new(GitHubConfig::disabled(), shared)
            .await
            .unwrap(),
    );
    let content = Arc::new(ContentAPI::new(github.clone()));
    let state = AppState::new(
        AppFullSettings::default(),
        github,
        content,
        None,
        None,
        None,
        "session".into(),
    )
    .await
    .expect("application state");

    let pages = data.path().join("pages");
    std::fs::create_dir(&pages).unwrap();
    std::fs::write(pages.join("Page.md"), PUBLIC).unwrap();
    let mirror = MirrorPaths {
        pages: pages.clone(),
        metadata: data.path().join("mirror.json"),
    };
    let source = Arc::new(OnePage {
        bases: vec!["knowledge".into()],
        text: Mutex::new(PUBLIC.into()),
    });
    // Once the state's own sync has its turn, which shows in the source it names,
    // those below wait for it.
    let settings = state.sqlite_settings_repository.clone();
    while settings
        .get_sync_config("corpus_source_identity")
        .await
        .unwrap()
        .is_none()
    {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    macro_rules! service {
        ($make:ident $(, $candidates:expr)?) => {
            GitHubSyncService::$make(
                source.clone(),
                state.graph_adapter.clone() as Arc<dyn KnowledgeGraphRepository>,
                state.ontology_repository.clone(),
                state.sqlite_settings_repository.clone(),
                state.ontology_inference_engine.clone(),
                $($candidates,)?
            )
        };
    }
    // The server's own service has the mirror its corpus fills, and no other.
    assert_eq!(
        service!(for_server, state.candidate_repository.clone()).mirror_pages(),
        None
    );
    std::env::set_var("CORPUS_SOURCE", "github");
    assert_eq!(
        service!(for_server, state.candidate_repository.clone()).mirror_pages(),
        Some(std::path::Path::new(MARKDOWN_DIR))
    );
    let service = Arc::new(service!(new).with_mirror(Some(mirror)));
    let graph = state.graph_service_addr.clone();
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(state))
            .app_data(web::Data::new(service.clone()))
            .configure(visionclaw_server::handlers::api_handler::files::config),
    )
    .await;
    macro_rules! status {
        () => {{
            let ask = test::TestRequest::get()
                .uri("/files/get_content/Page.md")
                .to_request();
            test::call_service(&app, ask).await.status().as_u16()
        }};
    }
    macro_rules! sync {
        ($shown:expr) => {{
            service.sync_graphs().await.expect("sync");
            graph.send(ReloadGraphFromDatabase).await.unwrap().unwrap();
            let loaded = graph.send(GetGraphData).await.unwrap().unwrap();
            assert_eq!(loaded.nodes.iter().any(|n| n.label == "Page"), $shown);
        }};
    }

    assert_eq!(status!(), 404, "nothing is synced yet");
    sync!(true);
    assert_eq!(status!(), 200);
    *source.text.lock().unwrap() = PRIVATE.into();
    sync!(false);
    assert!(
        pages.join("Page.md").exists(),
        "without a list the sync touches no file"
    );
    assert_eq!(status!(), 404);
}

/// Both services the server builds follow the mirror: one runs the sync at the
/// start, the other those that are asked for.
#[::core::prelude::v1::test]
fn the_server_builds_its_sync_services_with_the_mirror() {
    for file in ["src/main.rs", "src/app_state.rs"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
        let text = std::fs::read_to_string(path).unwrap();
        assert!(text.contains("GitHubSyncService::for_server("), "{file}");
        assert!(!text.contains("GitHubSyncService::new("), "{file}");
    }
}
