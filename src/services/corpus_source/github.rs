// src/services/corpus_source/github.rs
//! [`CorpusSource`] over the GitHub corpus repository — the pre-ADR-2114
//! behaviour, unchanged, now expressed through the port.

use async_trait::async_trait;
use log::{info, warn};
use std::sync::Arc;

use super::{CorpusPage, CorpusSource, SourceDescriptor};
use crate::services::github::content_enhanced::EnhancedContentAPI;
use crate::services::github::types::GitHubFileBasicMetadata;

/// Reads the corpus from a GitHub repository via the Trees API (with a
/// Contents API fallback), keyed on blob SHAs.
pub struct GitHubSource {
    content_api: Arc<EnhancedContentAPI>,
    base_paths: Vec<String>,
    location: String,
    /// Listings through the Contents API, which skips a folder it cannot read.
    fallback_listings: std::sync::atomic::AtomicU64,
}

impl GitHubSource {
    /// Wrap a configured content API.
    pub fn new(content_api: Arc<EnhancedContentAPI>) -> Self {
        let base_paths = content_api.base_paths().to_vec();
        let location = content_api.location();
        Self {
            content_api,
            base_paths,
            location,
            fallback_listings: Default::default(),
        }
    }
}

/// The GitHub blob SHA is the change marker; the raw download URL is the
/// fetch handle.
fn page_from_metadata(file: GitHubFileBasicMetadata) -> CorpusPage {
    CorpusPage {
        name: file.name,
        path: file.path,
        change_marker: file.sha,
        size: file.size,
        fetch_ref: file.download_url,
    }
}

#[async_trait]
impl CorpusSource for GitHubSource {
    fn describe(&self) -> SourceDescriptor {
        SourceDescriptor {
            kind: "github",
            location: self.location.clone(),
            base_paths: self.base_paths.clone(),
        }
    }

    fn base_paths(&self) -> &[String] {
        &self.base_paths
    }

    async fn list_pages(&self) -> Result<Vec<CorpusPage>, String> {
        let files = match self.content_api.list_markdown_files_via_tree().await {
            Ok(files) => {
                info!("Trees API returned {} markdown files", files.len());
                files
            }
            Err(e) => {
                warn!("Trees API failed ({}), falling back to Contents API", e);
                self.fallback_listings
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                self.content_api
                    .list_markdown_files("")
                    .await
                    .map_err(|e| format!("GitHub API error: {}", e))?
            }
        };
        Ok(files.into_iter().map(page_from_metadata).collect())
    }

    fn incomplete_listings(&self) -> u64 {
        self.content_api.truncated_listings()
            + self
                .fallback_listings
                .load(std::sync::atomic::Ordering::SeqCst)
    }

    async fn files_left_out(&self) -> Result<Vec<String>, String> {
        self.content_api
            .files_left_out()
            .ok_or_else(|| "no complete listing of the repository yet".into())
    }

    fn page_at(&self, path: &str) -> Option<CorpusPage> {
        Some(CorpusPage {
            name: path.rsplit('/').next().unwrap_or(path).to_string(),
            path: path.to_string(),
            change_marker: String::new(),
            size: 0,
            fetch_ref: self.content_api.download_url(path),
        })
    }

    async fn list_pages_under(&self, prefix: &str) -> Result<Vec<CorpusPage>, String> {
        let files = self
            .content_api
            .list_markdown_files(prefix)
            .await
            .map_err(|e| format!("GitHub API error: {}", e))?;
        Ok(files.into_iter().map(page_from_metadata).collect())
    }

    async fn fetch_page(&self, page: &CorpusPage) -> Result<String, String> {
        self.content_api
            .fetch_file_content(&page.fetch_ref)
            .await
            .map_err(|e| format!("Failed to fetch content: {}", e))
    }

    /// Batched GraphQL `history` queries for the pages being built; the listing itself carries
    /// no commit times.
    async fn page_history(&self, pages: &[CorpusPage]) -> super::HistoryMap {
        let paths: Vec<String> = pages.iter().map(|p| p.path.clone()).collect();
        self.content_api.commit_history(&paths).await
    }
}
