//! GitHub service module providing API interactions for content
//!
//! This module is split into:
//! - Content API: Handles fetching and checking markdown files
//! - Common types and error handling
//! - Configuration: Environment-based configuration

pub mod api;
pub mod config;
pub mod content_enhanced;
pub mod types;
pub mod url_path;

pub use api::GitHubClient;
pub use config::GitHubConfig;
pub use content_enhanced::EnhancedContentAPI as ContentAPI;
pub use types::{GitHubError, GitHubFile, GitHubFileMetadata};

// Re-export commonly used types for convenience
pub use types::ContentResponse;
