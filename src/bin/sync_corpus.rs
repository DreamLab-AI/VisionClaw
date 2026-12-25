// src/bin/sync_corpus.rs
//! Corpus sync binary (ADR-2114) — ingests every markdown page from the
//! configured [`CorpusSource`] into Oxigraph via `sync_graphs()`.
//!
//! The source is `CORPUS_SOURCE=local|github`, defaulting to the local vault
//! at `VAULT_ROOT` when that is set. GitHub credentials are read only when the
//! GitHub source is selected.

use std::sync::Arc;
use tokio::sync::RwLock;
use visionclaw_server::adapters::{
    OxigraphGraphRepository, OxigraphOntologyRepository, SqliteSettingsRepository,
};
use visionclaw_server::config::AppFullSettings;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_source::{
    corpus_source_kind, CorpusSource, CorpusSourceKind, GitHubSource, LocalDirectorySource,
};
use visionclaw_server::services::github::api::GitHubClient;
use visionclaw_server::services::github::config::GitHubConfig;
use visionclaw_server::services::github::content_enhanced::EnhancedContentAPI;
use visionclaw_server::services::github_sync_service::GitHubSyncService;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    // Before the runtime: the environment must not change once other threads may read it.
    if let Some(warning) = visionclaw_server::config::env_file::load() {
        log::warn!("{warning}");
    }
    tokio::runtime::Runtime::new()?.block_on(sync())
}

async fn sync() -> Result<(), Box<dyn std::error::Error>> {
    log::info!("Starting full corpus sync (Oxigraph backend)");

    // Open Oxigraph store for both KG and ontology (ADR-11 — single embedded store)
    let data_dir = std::env::var("DATA_DIR").unwrap_or_else(|_| "./data".to_string());
    let oxigraph_path = std::path::Path::new(&data_dir).join("oxigraph");
    log::info!("Opening Oxigraph store at {}", oxigraph_path.display());
    let onto_repo = Arc::new(
        OxigraphOntologyRepository::open(&oxigraph_path)
            .await
            .map_err(|e| format!("Failed to open Oxigraph store: {}", e))?,
    );
    let kg_repo = Arc::new(OxigraphGraphRepository::from_store(
        onto_repo.store().clone(),
    ));
    log::info!("Oxigraph store opened successfully");

    // SQLite settings repository (shared with sync metadata)
    let settings_db_path = std::path::Path::new(&data_dir).join("settings.sqlite3");
    let sqlite_settings_repo = Arc::new(
        SqliteSettingsRepository::open(&settings_db_path)
            .await
            .map_err(|e| format!("Failed to open SQLite settings: {}", e))?,
    );

    // The corpus source. The GitHub client is built only when the GitHub
    // source is selected, so a local sync needs no credentials.
    let corpus_source: Arc<dyn CorpusSource> = match corpus_source_kind() {
        CorpusSourceKind::Local => Arc::new(LocalDirectorySource::from_env()?),
        CorpusSourceKind::GitHub => {
            let github_config = GitHubConfig::from_env()?;
            let settings = Arc::new(RwLock::new(AppFullSettings::default()));
            let github_client = Arc::new(GitHubClient::new(github_config, settings).await?);
            Arc::new(GitHubSource::new(Arc::new(EnhancedContentAPI::new(
                github_client,
            ))))
        }
    };

    log::info!("Corpus source: {}", corpus_source.describe());

    // Create sync service
    let sync_service = GitHubSyncService::new(
        corpus_source,
        kg_repo.clone()
            as Arc<
                dyn visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository,
            >,
        onto_repo,
        sqlite_settings_repo,
        // The CLI has no routes to serve; its engine lives for this sync only.
        Arc::new(tokio::sync::RwLock::new(
            visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine::new(),
        )),
    );

    log::info!("Starting sync...");

    let stats = sync_service.sync_graphs().await?;

    println!("\nSync complete!");
    println!("{}", "=".repeat(50));
    println!("  Total files found:        {}", stats.total_files);
    println!("  KG files processed:       {}", stats.kg_files_processed);
    println!(
        "  Ontology files processed: {}",
        stats.ontology_files_processed
    );
    println!("  Skipped (unchanged):      {}", stats.skipped_files);
    println!("  Total nodes:              {}", stats.total_nodes);
    println!("  Total edges:              {}", stats.total_edges);
    println!("  Duration:                 {:?}", stats.duration);
    println!("{}", "=".repeat(50));

    if !stats.errors.is_empty() {
        println!("\nErrors ({}):", stats.errors.len());
        for (i, error) in stats.errors.iter().enumerate().take(10) {
            println!("  {}. {}", i + 1, error);
        }
        if stats.errors.len() > 10 {
            println!("  ... and {} more", stats.errors.len() - 10);
        }
    }

    // Optional verification receipt over the actual persisted graph. This is
    // deliberately independent of the CLI's progress text and exit status.
    if let Ok(path) = std::env::var("SYNC_GRAPH_REPORT_PATH") {
        let graph = kg_repo.load_graph().await?;
        let file = std::fs::File::create(path)?;
        serde_json::to_writer(std::io::BufWriter::new(file), &graph)?;
    }
    if !stats.errors.is_empty() {
        return Err(format!("corpus sync reported {} errors", stats.errors.len()).into());
    }

    Ok(())
}
