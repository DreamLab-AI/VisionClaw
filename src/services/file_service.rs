use super::github::{ContentAPI, GitHubClient, GitHubConfig};
use crate::config::AppFullSettings;
use crate::time;
use actix_web::web;
use chrono::Utc;
use log::{debug, error, info, warn};
use rand::Rng;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::error::Error as StdError;
use std::fs;
use std::fs::File;
use std::io::Error;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::RwLock;
use tokio::time::sleep;
use visionclaw_domain::models::edge::Edge as AppEdge;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::metadata::{Metadata, MetadataOps, MetadataStore};
use visionclaw_domain::models::node::Node as AppNode; // Use an alias to avoid confusion
use visionclaw_domain::relations::{Producer, RelationSchema};
use visionclaw_domain::vault;

// Constants
pub(crate) const METADATA_PATH: &str = "/workspace/ext/data/metadata/metadata.json";
const BASE_PATH_MARKER: &str = "/workspace/ext/data/metadata/base_path.txt";
pub const MARKDOWN_DIR: &str = "/workspace/ext/data/markdown";
const GITHUB_API_DELAY: Duration = Duration::from_millis(500);

#[derive(Serialize, Deserialize, Clone)]
pub struct ProcessedFile {
    pub file_name: String,
    pub content: String,
    pub is_public: bool,
    pub metadata: Metadata,
}

/// Temporary struct for extracting ontology data from markdown
#[derive(Default)]
struct OntologyData {
    term_id: Option<String>,
    preferred_term: Option<String>,
    source_domain: Option<String>,
    ontology_status: Option<String>,
    owl_class: Option<String>,
    owl_physicality: Option<String>,
    owl_role: Option<String>,
    quality_score: Option<f64>,
    authority_score: Option<f64>,
    belongs_to_domain: Vec<String>,
    maturity: Option<String>,
    is_subclass_of: Vec<String>,
    definition: Option<String>,
}

/// What [`FileService::initialize_local_storage`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalStorageSync {
    /// The local markdown mirror is valid or was refreshed from GitHub.
    Synced,
    /// The corpus is local, so there is no GitHub mirror to maintain.
    SkippedLocalCorpus,
}

/// What [`FileService::fetch_and_process_files`] did with one listed page.
enum MirrorOutcome {
    /// Fetched and written to the mirror.
    Fetched(Box<ProcessedFile>),
    /// The mirrored copy (by base name) is current and may stay.
    Unchanged(String),
    /// The page (by base name) is not published, so it must not be mirrored.
    Refused(String),
}

pub struct FileService {
    _settings: Arc<RwLock<AppFullSettings>>,

    node_id_counter: AtomicU32,
}

impl FileService {
    pub fn new(_settings: Arc<RwLock<AppFullSettings>>) -> Self {
        let service = Self {
            _settings,
            node_id_counter: AtomicU32::new(1),
        };

        if let Ok(metadata) = Self::load_or_create_metadata() {
            let max_id = metadata.get_max_node_id();
            if max_id > 0 {
                service.node_id_counter.store(max_id + 1, Ordering::SeqCst);
                info!(
                    "Initialized node ID counter to {} based on existing metadata",
                    max_id + 1
                );
            }
        }

        service
    }

    fn get_next_node_id(&self) -> u32 {
        self.node_id_counter.fetch_add(1, Ordering::SeqCst)
    }

    fn update_node_ids(&self, processed_files: &mut Vec<ProcessedFile>) {
        for processed_file in processed_files {
            if processed_file.metadata.node_id == "0" {
                processed_file.metadata.node_id = self.get_next_node_id().to_string();
            }
        }
    }

    pub async fn process_file_upload(&self, payload: web::Bytes) -> Result<GraphData, Error> {
        let content = String::from_utf8(payload.to_vec())
            .map_err(|e| Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
        let metadata = Self::load_or_create_metadata().map_err(Error::other)?;
        let mut graph_data = GraphData::new();

        let temp_filename = format!("temp_{}.md", time::timestamp_seconds());
        let temp_path = format!("{}/{}", MARKDOWN_DIR, temp_filename);
        if let Err(e) = fs::write(&temp_path, &content) {
            return Err(Error::other(e.to_string()));
        }

        let valid_nodes: Vec<String> = metadata
            .keys()
            .map(|name| name.trim_end_matches(".md").to_string())
            .collect();

        let references = Self::extract_references(&content, &valid_nodes);
        let topic_counts = Self::convert_references_to_topic_counts(references);

        // Create metadata with ontology fields extracted
        let mut file_metadata = Self::create_metadata_with_ontology(
            temp_filename.clone(),
            &content,
            self.get_next_node_id().to_string(),
            time::now(),
            None,
        );
        file_metadata.topic_counts = topic_counts;
        file_metadata.change_count = Some(1);

        graph_data
            .metadata
            .insert(temp_filename.clone(), file_metadata);

        if let Err(e) = fs::remove_file(&temp_path) {
            error!("Failed to remove temporary file: {}", e);
        }

        Ok(graph_data)
    }

    pub async fn list_files(&self) -> Result<Vec<String>, Error> {
        let metadata = Self::load_or_create_metadata().map_err(Error::other)?;
        Ok(metadata.keys().cloned().collect())
    }

    pub async fn load_file(&self, filename: &str) -> Result<GraphData, Error> {
        let file_path = format!("{}/{}", MARKDOWN_DIR, filename);
        if !Path::new(&file_path).exists() {
            return Err(Error::new(
                std::io::ErrorKind::NotFound,
                format!("File not found: {}", filename),
            ));
        }

        let content = fs::read_to_string(&file_path).map_err(|e| Error::other(e.to_string()))?;
        let metadata = Self::load_or_create_metadata().map_err(Error::other)?;
        let mut graph_data = GraphData::new();

        let valid_nodes: Vec<String> = metadata
            .keys()
            .map(|name| name.trim_end_matches(".md").to_string())
            .collect();

        let references = Self::extract_references(&content, &valid_nodes);
        let topic_counts = Self::convert_references_to_topic_counts(references);

        // Create metadata with ontology fields extracted
        let mut file_metadata = Self::create_metadata_with_ontology(
            filename.to_string(),
            &content,
            self.get_next_node_id().to_string(),
            time::now(),
            None,
        );
        file_metadata.topic_counts = topic_counts;

        graph_data
            .metadata
            .insert(filename.to_string(), file_metadata);

        Ok(graph_data)
    }

    pub fn load_or_create_metadata() -> Result<MetadataStore, String> {
        // Use the correct metadata path constant
        let metadata_dir = Path::new(METADATA_PATH)
            .parent()
            .unwrap_or(Path::new("/workspace/ext/data/metadata"));
        std::fs::create_dir_all(metadata_dir)
            .map_err(|e| format!("Failed to create metadata directory: {}", e))?;

        let metadata_path = METADATA_PATH;

        match File::open(metadata_path) {
            Ok(file) => {
                info!("Loading existing metadata from {}", metadata_path);
                serde_json::from_reader(file)
                    .map_err(|e| format!("Failed to parse metadata: {}", e))
            }
            _ => {
                info!("Creating new metadata file at {}", metadata_path);
                let empty_store = MetadataStore::default();
                let file = File::create(metadata_path)
                    .map_err(|e| format!("Failed to create metadata file: {}", e))?;

                serde_json::to_writer_pretty(file, &empty_store)
                    .map_err(|e| format!("Failed to write metadata: {}", e))?;

                let metadata = std::fs::metadata(metadata_path)
                    .map_err(|e| format!("Failed to verify metadata file: {}", e))?;

                if !metadata.is_file() {
                    return Err("Metadata file was not created properly".to_string());
                }

                Ok(empty_store)
            }
        }
    }

    pub fn load_graph_data() -> Result<Option<GraphData>, String> {
        // Use metadata directory path for graph.json
        let metadata_dir = Path::new(METADATA_PATH)
            .parent()
            .unwrap_or(Path::new("/workspace/ext/data/metadata"));
        let graph_path = metadata_dir.join("graph.json");

        match File::open(&graph_path) {
            Ok(file) => {
                info!("Loading existing graph data from {:?}", graph_path);
                match serde_json::from_reader(file) {
                    Ok(graph) => {
                        info!("Successfully loaded graph data with positions");
                        Ok(Some(graph))
                    }
                    Err(e) => {
                        error!("Failed to parse graph.json: {}", e);
                        Ok(None)
                    }
                }
            }
            Err(e) => {
                info!(
                    "No existing graph.json found: {}. Will generate positions.",
                    e
                );
                Ok(None)
            }
        }
    }

    fn calculate_node_size(file_size: usize) -> f64 {
        const BASE_SIZE: f64 = 1000.0;
        const MIN_SIZE: f64 = 5.0;
        const MAX_SIZE: f64 = 50.0;

        let size = (file_size as f64 / BASE_SIZE).min(5.0);
        MIN_SIZE + (size * (MAX_SIZE - MIN_SIZE) / 5.0)
    }

    fn extract_references(content: &str, valid_nodes: &[String]) -> Vec<String> {
        let mut references = Vec::new();
        let content_lower = content.to_lowercase();

        for node_name in valid_nodes {
            let node_name_lower = node_name.to_lowercase();

            let pattern = format!(r"\b{}\b", regex::escape(&node_name_lower));
            if let Ok(re) = Regex::new(&pattern) {
                let count = re.find_iter(&content_lower).count();

                if count > 0 {
                    debug!("Found {} references to {} in content", count, node_name);

                    for _ in 0..count {
                        references.push(node_name.clone());
                    }
                }
            }
        }

        references
    }

    fn convert_references_to_topic_counts(references: Vec<String>) -> HashMap<String, usize> {
        let mut topic_counts = HashMap::new();
        for reference in references {
            *topic_counts.entry(reference).or_insert(0) += 1;
        }
        topic_counts
    }

    /// Mirror the GitHub corpus into [`MARKDOWN_DIR`] at startup.
    ///
    /// Only a GitHub corpus needs the mirror. A local corpus (ADR-2114) is
    /// ingested straight from the mounted vault, and `MARKDOWN_DIR` is mounted
    /// read-only in the dev compose, so the mirror is skipped without touching
    /// the filesystem or the network.
    pub async fn initialize_local_storage(
        settings: Arc<RwLock<AppFullSettings>>,
        corpus: crate::services::corpus_source::CorpusSourceKind,
    ) -> Result<LocalStorageSync, Box<dyn StdError + Send + Sync>> {
        if corpus == crate::services::corpus_source::CorpusSourceKind::Local {
            info!(
                "Corpus source is local (ADR-2114): skipping the GitHub markdown mirror into {}",
                MARKDOWN_DIR
            );
            return Ok(LocalStorageSync::SkippedLocalCorpus);
        }
        let _filling = crate::services::markdown_mirror::MIRROR_BEING_FILLED
            .write()
            .await;

        let github_config =
            GitHubConfig::from_env().map_err(|e| Box::new(e) as Box<dyn StdError + Send + Sync>)?;

        // Detect base path change — wipe local cache if the source set changed.
        // Key on the full path set so adding/removing a source dir is detected.
        let current_base_path = github_config.base_paths.join(",");
        if Self::base_path_changed(&current_base_path) {
            info!(
                "GITHUB ingest paths changed to '{}' — clearing local file cache for fresh ingest",
                current_base_path
            );
            Self::clear_local_cache();
            Self::save_base_path_marker(&current_base_path);
        }

        let github = GitHubClient::new(github_config, Arc::clone(&settings)).await?;
        let content_api = ContentAPI::new(Arc::new(github));

        if Self::has_valid_local_setup() {
            info!("Valid local setup found, skipping initialization");
            return Ok(LocalStorageSync::Synced);
        }

        info!("Initializing local storage with files from GitHub");

        Self::ensure_directories()?;

        let basic_github_files = content_api.list_markdown_files("").await?;
        info!(
            "Found {} markdown files in GitHub",
            basic_github_files.len()
        );

        let mut metadata_store = MetadataStore::new();

        const BATCH_SIZE: usize = 5;
        for chunk in basic_github_files.chunks(BATCH_SIZE) {
            let mut futures = Vec::new();

            for file_basic_meta in chunk {
                let file_basic_meta = file_basic_meta.clone();
                let content_api = content_api.clone();

                futures.push(async move {
                    let file_extended_meta = match content_api
                        .get_file_metadata_extended(&file_basic_meta.path)
                        .await
                    {
                        Ok(meta) => meta,
                        Err(e) => {
                            error!(
                                "Failed to get extended metadata for {}: {}",
                                file_basic_meta.name, e
                            );
                            return Err(e);
                        }
                    };

                    match content_api
                        .fetch_file_content(&file_extended_meta.download_url)
                        .await
                    {
                        Ok(content) => {
                            // ADR-2040 §V4 gate, by the page's repository path: the
                            // mirror is flat, so this is the last place that knows
                            // the page's folder and vault.
                            if !Self::mirror_admits(&content, &file_extended_meta.path) {
                                debug!(
                                    "Not mirroring a page that is not published: {}",
                                    file_basic_meta.name
                                );
                                return Ok(None);
                            }

                            let file_path = format!("{}/{}", MARKDOWN_DIR, file_extended_meta.name);
                            if let Err(e) = fs::write(&file_path, &content) {
                                error!("Failed to write file {}: {}", file_path, e);
                                return Err(e.into());
                            }

                            info!(
                                "fetch_and_process_files: Successfully wrote {} to {}",
                                file_extended_meta.name, file_path
                            );

                            Ok(Some((file_extended_meta, content)))
                        }
                        Err(e) => {
                            error!(
                                "Failed to fetch content for {}: {}",
                                file_extended_meta.name, e
                            );
                            Err(e)
                        }
                    }
                });
            }

            let results = futures::future::join_all(futures).await;

            for result in results {
                match result {
                    Ok(Some((file_extended_meta, content))) => {
                        // Create metadata with ontology fields extracted
                        let metadata = Self::create_metadata_with_ontology(
                            file_extended_meta.name.clone(),
                            &content,
                            "0".to_string(), // Will be assigned later
                            file_extended_meta.last_content_modified,
                            Some(file_extended_meta.sha.clone()),
                        );

                        metadata_store.insert(file_extended_meta.name, metadata);
                    }
                    Ok(None) => continue,
                    Err(e) => {
                        error!("Failed to process file in batch: {}", e);
                    }
                }
            }

            sleep(GITHUB_API_DELAY).await;
        }

        Self::update_topic_counts(&mut metadata_store)?;

        info!("Saving metadata for {} public files", metadata_store.len());
        Self::save_metadata(&metadata_store)?;

        // Record current base path for future change detection
        Self::save_base_path_marker(&current_base_path);

        info!(
            "Initialization complete. Processed {} public files",
            metadata_store.len()
        );
        Ok(LocalStorageSync::Synced)
    }

    fn update_topic_counts(metadata_store: &mut MetadataStore) -> Result<(), Error> {
        let valid_nodes: Vec<String> = metadata_store
            .keys()
            .map(|name| name.trim_end_matches(".md").to_string())
            .collect();

        for file_name in metadata_store.keys().cloned().collect::<Vec<_>>() {
            let file_path = format!("{}/{}", MARKDOWN_DIR, file_name);
            if let Ok(content) = fs::read_to_string(&file_path) {
                let references = Self::extract_references(&content, &valid_nodes);
                let topic_counts = Self::convert_references_to_topic_counts(references);

                if let Some(metadata) = metadata_store.get_mut(&file_name) {
                    metadata.topic_counts = topic_counts;
                }
            }
        }

        Ok(())
    }

    fn has_valid_local_setup() -> bool {
        if let Ok(metadata_content) = fs::read_to_string(METADATA_PATH) {
            if metadata_content.trim().is_empty() {
                return false;
            }

            if let Ok(metadata) = serde_json::from_str::<MetadataStore>(&metadata_content) {
                return metadata.validate_files(MARKDOWN_DIR);
            }
        }
        false
    }

    /// Check if GITHUB_BASE_PATH changed since last successful sync
    fn base_path_changed(current_base_path: &str) -> bool {
        match fs::read_to_string(BASE_PATH_MARKER) {
            Ok(stored) => stored.trim() != current_base_path.trim(),
            Err(_) => false, // No marker = first run, not a "change"
        }
    }

    /// Record the current base path for future change detection
    fn save_base_path_marker(base_path: &str) {
        if let Some(parent) = Path::new(BASE_PATH_MARKER).parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(e) = fs::write(BASE_PATH_MARKER, base_path) {
            warn!("Failed to write base path marker: {}", e);
        }
    }

    /// Clear local markdown files and metadata for a fresh ingest
    fn clear_local_cache() {
        // Remove metadata.json
        if let Err(e) = fs::remove_file(METADATA_PATH) {
            if e.kind() != std::io::ErrorKind::NotFound {
                warn!("Failed to remove {}: {}", METADATA_PATH, e);
            }
        }

        // Remove all .md files from the markdown directory
        if let Ok(entries) = fs::read_dir(MARKDOWN_DIR) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|ext| ext == "md") {
                    if let Err(e) = fs::remove_file(&path) {
                        warn!("Failed to remove {}: {}", path.display(), e);
                    }
                }
            }
        }
        info!("Local file cache cleared (metadata.json + markdown files)");
    }

    fn ensure_directories() -> Result<(), Error> {
        let markdown_dir = Path::new(MARKDOWN_DIR);
        let metadata_path = Path::new(METADATA_PATH);

        info!("Ensuring directories exist...");
        info!(
            "MARKDOWN_DIR (absolute): {:?}",
            fs::canonicalize(markdown_dir.parent().unwrap_or(Path::new("/")))
                .unwrap_or_else(|_| markdown_dir.to_path_buf())
        );
        info!(
            "METADATA_PATH (absolute): {:?}",
            fs::canonicalize(metadata_path.parent().unwrap_or(Path::new("/")))
                .unwrap_or_else(|_| metadata_path.to_path_buf())
        );

        if !markdown_dir.exists() {
            info!("Creating markdown directory at {:?}", markdown_dir);
            fs::create_dir_all(markdown_dir)
                .map_err(|e| Error::other(format!("Failed to create markdown directory: {}", e)))?;

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(markdown_dir, fs::Permissions::from_mode(0o777)).map_err(
                    |e| {
                        Error::other(format!(
                            "Failed to set markdown directory permissions: {}",
                            e
                        ))
                    },
                )?;
            }
        }

        let metadata_dir = Path::new(METADATA_PATH)
            .parent()
            .expect("METADATA_PATH constant has a known parent directory");
        if !metadata_dir.exists() {
            info!("Creating metadata directory at {:?}", metadata_dir);
            fs::create_dir_all(metadata_dir)
                .map_err(|e| Error::other(format!("Failed to create metadata directory: {}", e)))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(metadata_dir, fs::Permissions::from_mode(0o777)).map_err(
                    |e| {
                        Error::other(format!(
                            "Failed to set metadata directory permissions: {}",
                            e
                        ))
                    },
                )?;
            }
        }

        let test_file = format!("{}/test_permissions", MARKDOWN_DIR);
        match fs::write(&test_file, "test") {
            Ok(_) => {
                info!("Successfully wrote test file to {}", test_file);
                fs::remove_file(&test_file)
                    .map_err(|e| Error::other(format!("Failed to remove test file: {}", e)))?;
                info!("Successfully removed test file");
                info!("Directory permissions verified");
                Ok(())
            }
            Err(e) => {
                error!("Failed to verify directory permissions: {}", e);
                if let Ok(current_dir) = std::env::current_dir() {
                    error!("Current directory: {:?}", current_dir);
                }
                if let Ok(dir_contents) = fs::read_dir(MARKDOWN_DIR) {
                    error!("Directory contents: {:?}", dir_contents);
                }
                Err(Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("Failed to verify directory permissions: {}", e),
                ))
            }
        }
    }

    pub fn save_metadata(metadata: &MetadataStore) -> Result<(), Error> {
        let json = crate::utils::json::to_json_pretty(metadata)
            .map_err(|e| Error::other(e.to_string()))?;
        fs::write(METADATA_PATH, json).map_err(|e| Error::other(e.to_string()))?;
        Ok(())
    }

    /// Scan local markdown files and create metadata from them.
    ///
    /// This is the fallback used when GitHub sync fails or when local files
    /// exist. ADR-2014/2040: it applies **the same inclusion gate** as the
    /// GitHub path. It previously did not — the check was commented out with
    /// "Include ALL files regardless of public status", so every `.md` under
    /// the markdown directory entered the metadata store and, through it, the
    /// knowledge graph. A private page was one failed sync away from being
    /// ingested, which made the gate a property of which code path ran rather
    /// than a property of the corpus.
    ///
    /// Excluded pages are counted and logged so a surprising fallback result is
    /// legible rather than silent.
    pub fn scan_local_files_to_metadata() -> Result<MetadataStore, String> {
        Self::scan_local_files_to_metadata_in(Path::new(MARKDOWN_DIR))
    }

    /// [`scan_local_files_to_metadata`](Self::scan_local_files_to_metadata) over
    /// an explicit directory. Separated so the inclusion gate can be exercised
    /// against a fixture corpus without a configured markdown directory.
    pub fn scan_local_files_to_metadata_in(markdown_dir: &Path) -> Result<MetadataStore, String> {
        info!(
            "Scanning local markdown files from {}",
            markdown_dir.display()
        );

        if !markdown_dir.exists() {
            return Err(format!(
                "Markdown directory does not exist: {}",
                markdown_dir.display()
            ));
        }

        let mut metadata_store = MetadataStore::new();
        let mut node_id_counter: u32 = 1;
        let mut excluded: usize = 0;

        // Read all .md files from the directory
        let entries = fs::read_dir(markdown_dir)
            .map_err(|e| format!("Failed to read markdown directory: {}", e))?;

        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "md") {
                let file_name = match path.file_name().and_then(|n| n.to_str()) {
                    Some(name) => name.to_string(),
                    None => continue,
                };

                // Read file content
                let content = match fs::read_to_string(&path) {
                    Ok(c) => c,
                    Err(e) => {
                        error!("Failed to read file {}: {}", file_name, e);
                        continue;
                    }
                };

                // ADR-2014/2040 — the inclusion gate, applied here exactly as
                // the GitHub sync path applies it. A page reaches the knowledge
                // graph because the corpus says so, never because this fallback
                // happened to be the code path that ran.
                if !Self::page_is_kg_included(&content) {
                    debug!("Excluding non-included file from local scan: {}", file_name);
                    excluded += 1;
                    continue;
                }

                debug!("Processing file: {}", file_name);

                // Create metadata with ontology fields
                let metadata = Self::create_metadata_with_ontology(
                    file_name.clone(),
                    &content,
                    node_id_counter.to_string(),
                    Utc::now(),
                    None, // No blob SHA for local files
                );

                metadata_store.insert(file_name, metadata);
                node_id_counter += 1;
            }
        }

        if excluded > 0 {
            info!(
                "Local scan: {} file(s) included, {} excluded by the ADR-2014 inclusion gate \
                 (public: true, or a valid owl-class)",
                metadata_store.len(),
                excluded
            );
        }

        // Update topic counts (cross-references between files)
        let valid_nodes: Vec<String> = metadata_store
            .keys()
            .map(|name| name.trim_end_matches(".md").to_string())
            .collect();

        for file_name in metadata_store.keys().cloned().collect::<Vec<_>>() {
            let file_path = format!("{}/{}", MARKDOWN_DIR, file_name);
            if let Ok(content) = fs::read_to_string(&file_path) {
                let references = Self::extract_references(&content, &valid_nodes);
                let topic_counts = Self::convert_references_to_topic_counts(references);

                if let Some(metadata) = metadata_store.get_mut(&file_name) {
                    metadata.topic_counts = topic_counts;
                }
            }
        }

        info!(
            "Local scan complete: Found {} markdown files",
            metadata_store.len()
        );

        // Save metadata to disk
        if !metadata_store.is_empty() {
            Self::save_metadata(&metadata_store)
                .map_err(|e| format!("Failed to save metadata: {}", e))?;
        }

        Ok(metadata_store)
    }

    fn calculate_sha1(content: &str) -> String {
        use sha1::{Digest, Sha1};
        let mut hasher = Sha1::new();
        hasher.update(content.as_bytes());
        format!("{:x}", hasher.finalize())
    }

    fn count_hyperlinks(content: &str) -> usize {
        let re = Regex::new(r"\[([^\]]+)\]\(([^)]+)\)").expect("Invalid regex pattern");
        re.find_iter(content).count()
    }

    /// Extract the page's formal class IRI (e.g. "mv:ArbitrationDecisionEngine").
    /// Used to surface ontology-tagged pages as ontology_node nodes so the
    /// dual-graph X-axis separation control has two populations to separate.
    ///
    /// Frontmatter `owl-class` (ADR-2040 §V2) is the only carrier: the corpus
    /// is frontmatter-only (ADR-2112), so an `owl:class::` body line is text.
    fn extract_owl_class_iri(content: &str) -> Option<String> {
        vault::parse(content, vault::Rules::PublicFlag).owl_class
    }

    /// The ADR-2040 §V4 inclusion gate: frontmatter `public: true`, or a
    /// non-empty `owl-class` (formal data ingests unconditionally).
    ///
    /// Delegates to `visionclaw_domain::vault` — the single parsing entry
    /// point. Only frontmatter counts: a `public:: true` line anywhere in the
    /// body is text, so a page that merely quotes the marker cannot leak.
    ///
    /// This is the flat legacy fallback (one markdown directory, no `working/`
    /// or `knowledge/` split and no vocabulary), so it reads `public: true`,
    /// the reading of every knowledge page and of a source with no
    /// vocabulary: a page that
    /// says only `visibility: public` is not admitted here, and a `visibility`
    /// that is not `public` vetoes `public: true`. The listing is one flat
    /// directory, so no page here sits in a held-back folder; the folder was
    /// judged when the page was mirrored (`mirror_admits`). The corpus sync,
    /// which has the vault layout and the vocabulary, applies the working-page
    /// rule (ADR-2221).
    fn page_is_kg_included(content: &str) -> bool {
        vault::parse(content, vault::Rules::PublicFlag).is_kg_included()
    }

    /// May the page at `repo_path` be written to the flat markdown mirror?
    ///
    /// The mirror drops the page's folder and vault: `knowledge/misc/X.md` and
    /// `working/X.md` both become `X.md`, and `get_content` then serves
    /// whatever says `public: true` there. So the folder and the vault are
    /// judged here. A page is mirrored when the estate's publication rule
    /// publishes it at `repo_path`, or when it is a formal class
    /// (ADR-2014/2040) that the flat reading will not serve.
    ///
    /// The mirror has no vocabulary, so a working page is held to
    /// `visibility: public`, the stricter of the two readings.
    pub(crate) fn mirror_admits(content: &str, repo_path: &str) -> bool {
        let rules = vault::Rules::strictest_for_path(repo_path);
        let here = vault::parse(content, rules);
        let served = vault::parse(content, vault::Rules::PublicFlag).public;
        here.public || (here.owl_class.is_some() && !served)
    }

    /// Whether the copy of `repo_path` already in the mirror `dir` may stay.
    /// A copy that is missing or unreadable has nothing to withdraw.
    fn judge_mirrored_copy(dir: &Path, name: String, repo_path: &str) -> MirrorOutcome {
        match fs::read_to_string(dir.join(&name)) {
            Ok(content) if !Self::mirror_admits(&content, repo_path) => {
                MirrorOutcome::Refused(name)
            }
            _ => MirrorOutcome::Unchanged(name),
        }
    }

    /// Remove one page from the mirror in `dir`, if it is there.
    fn remove_from_mirror(dir: &Path, name: &str) {
        match fs::remove_file(dir.join(name)) {
            Ok(()) => info!(
                "Removed {} from the markdown mirror: no longer published",
                name
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => error!("Failed to remove {} from the markdown mirror: {}", name, e),
        }
    }

    /// Extract ontology data from markdown content.
    ///
    /// Routes through `visionclaw_domain::vault` (ADR-2040 D4): the page's
    /// frontmatter supplies every field. This is metadata enrichment, NOT the
    /// inclusion gate; the gate is `page_is_kg_included`.
    fn extract_ontology_data(content: &str) -> OntologyData {
        let mut data = OntologyData::default();
        let meta = vault::parse(content, vault::Rules::PublicFlag);

        for (key, value) in &meta.extra {
            let value = value.as_str();
            match key.as_str() {
                "term-id" => data.term_id = Some(value.to_string()),
                "preferred-term" => data.preferred_term = Some(value.to_string()),
                "source-domain" => data.source_domain = Some(value.to_string()),
                "status" => data.ontology_status = Some(value.to_string()),
                "owl:class" | "owl-class" => data.owl_class = Some(value.to_string()),
                "owl:physicality" | "owl-physicality" => {
                    data.owl_physicality = Some(value.to_string())
                }
                "owl:role" | "owl-role" => data.owl_role = Some(value.to_string()),
                "quality-score" => data.quality_score = value.parse().ok(),
                "authority-score" => data.authority_score = value.parse().ok(),
                "maturity" => data.maturity = Some(value.to_string()),
                "definition" => data.definition = Some(value.to_string()),
                "belongsToDomain" => {
                    // Parse [[Domain1]], [[Domain2]] format
                    data.belongs_to_domain = value
                        .split(',')
                        .map(|s| {
                            s.trim()
                                .trim_start_matches("[[")
                                .trim_end_matches("]]")
                                .to_string()
                        })
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                "is-subclass-of" => {
                    // A frontmatter list arrives comma-joined in `extra`
                    // (`"[[A]], [[B]]"`), so split it back into parents.
                    data.is_subclass_of.extend(
                        value
                            .split(',')
                            .map(|s| {
                                s.trim()
                                    .trim_start_matches("[[")
                                    .trim_end_matches("]]")
                                    .to_string()
                            })
                            .filter(|s| !s.is_empty()),
                    );
                }
                _ => {}
            }
        }

        // §V2 keys parsed from the authoritative carrier outrank the raw scan.
        if meta.owl_class.is_some() {
            data.owl_class = meta.owl_class;
        }
        if meta.source_domain.is_some() {
            data.source_domain = meta.source_domain;
        }
        if meta.title.is_some() {
            data.preferred_term = meta.title;
        }

        data
    }

    /// The list entry of a page a sync wrote to the mirror. The sync does not know when the page
    /// was committed, so the times are those of the entry it replaces, if there is one.
    pub(crate) fn mirrored_metadata(
        name: &str,
        content: &str,
        blob_sha: String,
        replaced: Option<&Metadata>,
    ) -> Metadata {
        let entry = Self::create_metadata_with_ontology(
            name.to_string(),
            content,
            replaced.map_or_else(|| "0".to_string(), |old| old.node_id.clone()),
            Utc::now(),
            Some(blob_sha),
        );
        Metadata {
            last_modified: replaced.and_then(|old| old.last_modified),
            last_content_change: replaced.and_then(|old| old.last_content_change),
            last_commit: replaced.and_then(|old| old.last_commit),
            ..entry
        }
    }

    /// Create Metadata with ontology fields populated
    fn create_metadata_with_ontology(
        file_name: String,
        content: &str,
        node_id: String,
        last_modified: chrono::DateTime<Utc>,
        file_blob_sha: Option<String>,
    ) -> Metadata {
        let file_size = content.len();
        let node_size = Self::calculate_node_size(file_size);
        let ontology = Self::extract_ontology_data(content);

        Metadata {
            file_name,
            file_size,
            node_size,
            node_id,
            hyperlink_count: Self::count_hyperlinks(content),
            sha1: Self::calculate_sha1(content),
            last_modified: Some(last_modified),
            last_content_change: Some(last_modified),
            last_commit: Some(last_modified),
            change_count: None,
            file_blob_sha,
            perplexity_link: String::new(),
            last_perplexity_process: None,
            topic_counts: HashMap::new(),
            // Ontology fields
            term_id: ontology.term_id,
            preferred_term: ontology.preferred_term,
            source_domain: ontology.source_domain,
            ontology_status: ontology.ontology_status,
            owl_class: ontology.owl_class,
            owl_physicality: ontology.owl_physicality,
            owl_role: ontology.owl_role,
            quality_score: ontology.quality_score,
            authority_score: ontology.authority_score,
            belongs_to_domain: ontology.belongs_to_domain,
            maturity: ontology.maturity,
            is_subclass_of: ontology.is_subclass_of,
            definition: ontology.definition,
        }
    }

    pub async fn fetch_and_process_files(
        &self,
        content_api: Arc<ContentAPI>,
        _settings: Arc<RwLock<AppFullSettings>>,
        metadata_store: &mut MetadataStore,
    ) -> Result<Vec<ProcessedFile>, Box<dyn StdError + Send + Sync>> {
        info!("fetch_and_process_files: Starting GitHub file fetch process");
        debug!("Attempting to fetch and process files from GitHub repository.");
        let mut processed_files = Vec::new();
        // Names this pass admitted (fetched or unchanged) and names it refused.
        let mut admitted = std::collections::HashSet::new();
        let mut refused = std::collections::HashSet::new();

        info!("fetch_and_process_files: Calling list_markdown_files...");
        let basic_github_files = match content_api.list_markdown_files("").await {
            Ok(files) => {
                info!(
                    "fetch_and_process_files: Successfully retrieved {} file entries from GitHub",
                    files.len()
                );
                debug!(
                    "GitHub API returned {} potential markdown files.",
                    files.len()
                );
                if files.is_empty() {
                    warn!("fetch_and_process_files: No markdown files found in GitHub repository");
                    warn!("fetch_and_process_files: Check GITHUB_OWNER, GITHUB_REPO, and GITHUB_BASE_PATH in .env");
                }
                files
            }
            Err(e) => {
                error!(
                    "fetch_and_process_files: Failed to list markdown files from GitHub: {}",
                    e
                );
                return Err(Box::new(e));
            }
        };

        info!(
            "fetch_and_process_files: Processing {} markdown files from GitHub",
            basic_github_files.len()
        );

        const BATCH_SIZE: usize = 5;
        let total_batches = basic_github_files.len().div_ceil(BATCH_SIZE);
        info!(
            "fetch_and_process_files: Processing files in {} batches of up to {} files each",
            total_batches, BATCH_SIZE
        );

        for (batch_idx, chunk) in basic_github_files.chunks(BATCH_SIZE).enumerate() {
            info!(
                "fetch_and_process_files: Processing batch {}/{} with {} files",
                batch_idx + 1,
                total_batches,
                chunk.len()
            );
            let mut futures = Vec::new();

            for file_basic_meta in chunk {
                let file_basic_meta = file_basic_meta.clone();
                let content_api = content_api.clone();
                let metadata_store_clone = metadata_store.clone();

                info!(
                    "fetch_and_process_files: Checking file: {}",
                    file_basic_meta.name
                );

                futures.push(async move {

                    let file_extended_meta = match content_api.get_file_metadata_extended(&file_basic_meta.path).await {
                        Ok(meta) => meta,
                        Err(e) => {
                            error!("Failed to get extended metadata for {}: {}", file_basic_meta.name, e);
                            return Err(e);
                        }
                    };


                    let needs_download = if let Some(existing_metadata) = metadata_store_clone.get(&file_extended_meta.name) {
                        if let Some(stored_sha) = &existing_metadata.file_blob_sha {
                            if stored_sha == &file_extended_meta.sha {
                                info!("fetch_and_process_files: File {} has unchanged SHA, skipping download", file_extended_meta.name);
                                false
                            } else {
                                info!("fetch_and_process_files: File {} SHA changed (old: {}, new: {})",
                                     file_extended_meta.name, stored_sha, file_extended_meta.sha);
                                true
                            }
                        } else {
                            info!("fetch_and_process_files: File {} has no stored SHA, will download", file_extended_meta.name);
                            true
                        }
                    } else {
                        info!("fetch_and_process_files: File {} is new, will download", file_extended_meta.name);
                        true
                    };

                    if !needs_download {
                        // The copy on disk may have been mirrored under an older
                        // rule, so it is judged again.
                        return Ok(Self::judge_mirrored_copy(
                            Path::new(MARKDOWN_DIR),
                            file_extended_meta.name,
                            &file_extended_meta.path,
                        ));
                    }


                    match content_api.fetch_file_content(&file_extended_meta.download_url).await {
                        Ok(content) => {
                            // ADR-2040 §V4 gate, by the page's repository path (see
                            // `mirror_admits`).
                            if !Self::mirror_admits(&content, &file_extended_meta.path) {
                                info!("fetch_and_process_files: File {} is not published, not mirrored",
                                     file_extended_meta.name);
                                return Ok(MirrorOutcome::Refused(file_extended_meta.name));
                            }

                            info!("fetch_and_process_files: File {} is marked as public, writing to disk", file_extended_meta.name);

                            let file_path = format!("{}/{}", MARKDOWN_DIR, file_extended_meta.name);
                            if let Err(e) = fs::write(&file_path, &content) {
                                error!("Failed to write file {}: {}", file_path, e);
                                return Err(e.into());
                            }

                            info!("fetch_and_process_files: Successfully wrote {} to {}", file_extended_meta.name, file_path);

                            // Create metadata with ontology fields extracted
                            let metadata = Self::create_metadata_with_ontology(
                                file_extended_meta.name.clone(),
                                &content,
                                "0".to_string(), // Will be assigned later
                                file_extended_meta.last_content_modified,
                                Some(file_extended_meta.sha.clone()),
                            );

                            Ok(MirrorOutcome::Fetched(Box::new(ProcessedFile {
                                file_name: file_extended_meta.name.clone(),
                                content,
                                is_public: true,
                                metadata,
                            })))
                        }
                        Err(e) => {
                            error!("Failed to fetch content for {}: {}", file_basic_meta.name, e);
                            Err(e)
                        }
                    }
                });
            }

            let results = futures::future::join_all(futures).await;

            for result in results {
                match result {
                    Ok(MirrorOutcome::Fetched(processed_file)) => {
                        admitted.insert(processed_file.file_name.clone());
                        processed_files.push(*processed_file);
                    }
                    Ok(MirrorOutcome::Unchanged(name)) => {
                        admitted.insert(name);
                    }
                    Ok(MirrorOutcome::Refused(name)) => {
                        refused.insert(name);
                    }
                    Err(e) => {
                        error!("Failed to process file in batch: {}", e);
                    }
                }
            }

            sleep(GITHUB_API_DELAY).await;
        }

        // A page that was published when it was mirrored and is not now must
        // stop being served. Two pages may share a base name, so a name another
        // page still publishes stays.
        for name in refused.difference(&admitted) {
            metadata_store.remove(name);
            Self::remove_from_mirror(Path::new(MARKDOWN_DIR), name);
        }

        self.update_node_ids(&mut processed_files);

        for processed_file in &processed_files {
            metadata_store.insert(
                processed_file.file_name.clone(),
                processed_file.metadata.clone(),
            );
        }

        Self::update_topic_counts(metadata_store)?;

        Ok(processed_files)
    }

    /// Load complete graph from local markdown files into the Oxigraph store (ADR-11).
    ///
    /// Routes through the `KnowledgeGraphRepository` port (`OxigraphGraphRepository`).
    ///
    /// **Idempotency (ADR-090 Phase B follow-up):** if the Oxigraph store
    /// already contains nodes (e.g. carried over from a previous session via
    /// the on-disk Oxigraph data directory), this method is a no-op. The
    /// background GitHub sync is the authoritative ingest path; the local
    /// `/workspace/ext/data/markdown/` cache should only seed an empty store
    /// for cold-start scenarios.
    ///
    /// Without this guard, every restart would clear the post-sync graph
    /// (~31k canonical entities) and replace it with the local cache (840
    /// legacy-format nodes) — silently regressing the corpus on every boot.
    ///
    /// Phase 2 note: stale-node pruning via SPARQL DELETE is not yet implemented.
    /// todo!("Phase 2: stale node pruning via OxigraphGraphRepository")
    pub async fn load_graph_from_files(
        graph_repo: &Arc<dyn crate::ports::knowledge_graph_repository::KnowledgeGraphRepository>,
    ) -> Result<(), String> {
        info!("Starting to load graph from local files into Oxigraph store (ADR-11)...");

        // Idempotency guard: skip if the store is already populated.
        match graph_repo.is_empty().await {
            Ok(false) => {
                info!("Oxigraph already populated — skipping local-file seed (the corpus sync is authoritative).");
                return Ok(());
            }
            Ok(true) => {
                info!("Oxigraph store is empty — proceeding with local-file seed.");
            }
            Err(e) => {
                warn!(
                    "Failed to ask whether the Oxigraph store is empty ({}); proceeding with seed anyway.",
                    e
                );
            }
        }

        let metadata = Self::load_or_create_metadata()?;
        if metadata.is_empty() {
            warn!("metadata.json is empty. No data to load into Oxigraph store.");
            return Ok(());
        }

        let mut graph_data = GraphData::new();

        // Phase 1: Create nodes and collect file contents + actual IDs.
        let mut term_to_id: HashMap<String, u32> = HashMap::new();
        let mut file_contents: Vec<(String, u32)> = Vec::new();

        for (filename, meta) in metadata.iter() {
            let file_path = Path::new(MARKDOWN_DIR).join(filename);
            let content = match fs::read_to_string(&file_path) {
                Ok(c) => c,
                Err(e) => {
                    error!(
                        "Failed to read file {}: {}. Skipping.",
                        file_path.display(),
                        e
                    );
                    continue;
                }
            };

            let meta_node_id = meta.node_id.parse::<u32>().unwrap_or(0);
            let mut node = AppNode::new_with_id(filename.clone(), Some(meta_node_id));
            node.label = meta.file_name.trim_end_matches(".md").to_string();
            node.size = Some(meta.node_size as f32);
            // ADR-2184/2185: last_modified, last_commit, change_count (RFC 3339 UTC). Node metadata
            // round-trips through Oxigraph, so these reach the graph the actor reloads.
            meta.temporal_keys().write(&mut node.metadata);

            // Detect ontology classification from file content.
            // Files declaring a frontmatter `owl-class: <iri>` are surfaced
            // as ontology nodes so the dual-graph (knowledge ↔ ontology) X-axis
            // separation control has something to separate.
            let owl_class_iri = Self::extract_owl_class_iri(&content);
            if owl_class_iri.is_some() {
                node.node_type = Some("ontology_node".to_string());
                node.owl_class_iri = owl_class_iri;
                node.color = Some("#B91C7B".to_string()); // magenta for ontology
            } else {
                node.node_type = Some("page".to_string());
                node.color = Some("#4A90E2".to_string()); // blue for knowledge
            }

            let mut rng = rand::thread_rng();
            node.data.x = rng.gen_range(-100.0..100.0);
            node.data.y = rng.gen_range(-100.0..100.0);
            node.data.z = rng.gen_range(-100.0..100.0);

            let actual_id = node.id;
            if let Some(ref term) = meta.preferred_term {
                term_to_id.insert(term.to_lowercase(), actual_id);
            }

            graph_data.nodes.push(node);
            file_contents.push((content, actual_id));
        }

        info!(
            "Phase 1: Created {} nodes, preferred_term mapping has {} entries",
            graph_data.nodes.len(),
            term_to_id.len()
        );

        // Phase 2: Extract edges from wikilinks.
        let wikilink_re =
            Regex::new(r"\[\[([^\]|]+)(?:\|[^\]]+)?\]\]").expect("Invalid wikilink regex");
        let mut seen_edges = std::collections::HashSet::new();

        for (content, source_id) in &file_contents {
            for cap in wikilink_re.captures_iter(content) {
                if let Some(link_match) = cap.get(1) {
                    let target = link_match.as_str().trim().to_lowercase();
                    if let Some(&target_id) = term_to_id.get(&target) {
                        let edge_key = (*source_id, target_id);
                        if target_id != *source_id && seen_edges.insert(edge_key) {
                            graph_data.edges.push(
                                AppEdge::new(
                                    *source_id,
                                    target_id,
                                    RelationSchema::builtin().producer_weight(Producer::Wikilink),
                                )
                                .with_edge_type(Producer::Wikilink.label().to_string()),
                            );
                        }
                    }
                }
            }
        }

        info!(
            "Total: {} nodes and {} edges ready for Oxigraph store.",
            graph_data.nodes.len(),
            graph_data.edges.len()
        );

        // Persist via KnowledgeGraphRepository port (OxigraphGraphRepository).
        // todo!("Phase 2: implement stale-node pruning via SPARQL DELETE WHERE")
        info!(
            "Upserting {} nodes into Oxigraph store...",
            graph_data.nodes.len()
        );
        if let Err(e) = graph_repo.save_graph(&graph_data).await {
            return Err(format!("Failed to save graph to Oxigraph store: {}", e));
        }

        info!(
            "Successfully synced Oxigraph store: {} nodes upserted from local files.",
            graph_data.nodes.len()
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::corpus_source::CorpusSourceKind;

    /// ADR-2114: with a local corpus the graph is ingested from the vault, so
    /// the legacy GitHub→markdown mirror must not run. It writes a probe file
    /// into MARKDOWN_DIR, which the dev compose mounts read-only, and logged
    /// "FAILED to sync from GitHub: Read-only file system" on every start.
    #[actix_web::test]
    async fn the_markdown_mirror_is_skipped_for_a_local_corpus() {
        let settings = Arc::new(RwLock::new(AppFullSettings::default()));
        let outcome = FileService::initialize_local_storage(settings, CorpusSourceKind::Local)
            .await
            .expect("a local corpus needs no GitHub mirror and cannot fail it");
        assert_eq!(outcome, LocalStorageSync::SkippedLocalCorpus);
    }
    #[derive(Deserialize)]
    struct Table {
        cases: Vec<Case>,
    }

    #[derive(Deserialize, Debug)]
    struct Case {
        vault: String,
        path: String,
        fields: String,
        public: bool,
        why: String,
    }

    /// ontomark's publication table, vendored by hash in `vault-core`.
    fn ontomark_cases() -> Vec<Case> {
        let text =
            include_str!("../../crates/vault-core/tests/fixtures/ontomark-visibility/cases.json");
        serde_json::from_str::<Table>(text).unwrap().cases
    }

    /// The whole journey of a GitHub page to an anonymous reader: the mirror
    /// gate, the flat file name, then the page server. Nothing ontomark holds
    /// back may come out, whichever folder or vault it started in.
    #[test]
    fn the_mirror_never_lets_the_page_server_serve_what_ontomark_holds_back() {
        use crate::handlers::api_handler::files::serve_file_content;
        let mut served_cases = 0;
        for (i, case) in ontomark_cases().iter().enumerate() {
            // With and without a formal class, which the gate also admits.
            for class in ["", "owl-class: mv:Thing\n"] {
                let dir = tempfile::tempdir().unwrap();
                let content = format!("---\ntype: Note\n{class}{}---\nBody.\n", case.fields);
                let repo_path = format!("{}/{}", case.vault, case.path);
                if FileService::mirror_admits(&content, &repo_path) {
                    fs::write(dir.path().join("X.md"), &content).unwrap();
                }
                let served = serve_file_content(dir.path(), "X.md", None, true)
                    .status()
                    .is_success();
                assert!(
                    case.public || !served,
                    "case {}: {repo_path} is served ({})",
                    i + 1,
                    case.why
                );
                served_cases += usize::from(served);
            }
        }
        // Not vacuous: every public case that says `public: true` is served.
        // The two that say only `visibility: public` are withheld, because the
        // flat mirror cannot tell a working page from a knowledge page.
        assert_eq!(served_cases, 2 * 6);
    }

    #[test]
    fn a_copy_mirrored_under_an_older_rule_is_withdrawn() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("X.md"), "---\npublic: true\n---\nBody.\n").unwrap();
        let judge = |path| FileService::judge_mirrored_copy(dir.path(), "X.md".into(), path);
        assert!(matches!(
            judge("knowledge/X.md"),
            MirrorOutcome::Unchanged(_)
        ));
        assert!(matches!(
            judge("knowledge/misc/X.md"),
            MirrorOutcome::Refused(_)
        ));
        assert!(matches!(judge("working/X.md"), MirrorOutcome::Refused(_)));
        FileService::remove_from_mirror(dir.path(), "X.md");
        assert!(!dir.path().join("X.md").exists());
        // Removing a page that is not there is not an error.
        FileService::remove_from_mirror(dir.path(), "X.md");
    }
}
