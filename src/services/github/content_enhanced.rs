use super::api::GitHubClient;
use super::types::GitHubFileBasicMetadata;
use super::url_path::{contents_url, raw_download_url};
use crate::errors::VisionClawResult;
use crate::utils::time;
use chrono::{DateTime, Utc};
use log::{debug, error, info, warn};
use serde_json::Value;
use std::sync::Arc;

/// The only hosts page content is fetched from, and the token sent to.
const CONTENT_HOSTS: [&str; 2] = ["api.github.com", "raw.githubusercontent.com"];

/// `download_url` as an address the GitHub token may be sent to: https, on the
/// default port of one of [`CONTENT_HOSTS`]. It is a value in a reply (or was
/// stored from one), so it is checked before the token is attached. The error
/// leaves out the query, which can hold a token.
fn credentialed_url(download_url: &str) -> Result<reqwest::Url, String> {
    let url = reqwest::Url::parse(download_url)
        .map_err(|e| format!("Not fetching page content: bad download URL: {e}"))?;
    let allowed = url.scheme() == "https"
        && url.host_str().is_some_and(|h| CONTENT_HOSTS.contains(&h))
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    if allowed {
        return Ok(url);
    }
    Err(format!(
        "Not fetching page content from {}://{}: the GitHub token is sent only to {} over https",
        url.scheme(),
        url.host_str().unwrap_or_default(),
        CONTENT_HOSTS.join(" and ")
    ))
}

/// The markdown files of a tree listing: the pages, each with its entry, and the paths of the
/// others. A page lies under ANY of `base_paths` (an empty one or `/` is the whole repository) and
/// outside the furniture, backup and app-config folders: the one ingest rule (ADR-2040 D6), the
/// same one the local walk prunes with.
fn split_tree<'a>(
    tree: &'a [Value],
    base_paths: &[String],
) -> (Vec<(&'a str, &'a Value)>, Vec<String>) {
    let prefixes: Vec<String> = base_paths
        .iter()
        .map(|p| p.trim_matches('/'))
        .filter(|p| !p.is_empty())
        .map(|p| format!("{p}/"))
        .collect();
    let mut pages = Vec::new();
    let mut others = Vec::new();
    for entry in tree {
        let path = entry["path"].as_str().unwrap_or("");
        if entry["type"].as_str() != Some("blob") || !path.to_ascii_lowercase().ends_with(".md") {
            continue;
        }
        let in_base = prefixes.is_empty() || prefixes.iter().any(|p| path.starts_with(p.as_str()));
        if in_base
            && path.ends_with(".md")
            && !visionclaw_domain::vault::is_repo_path_excluded_from_ingest(path, base_paths)
        {
            pages.push((path, entry));
        } else {
            others.push(path.to_string());
        }
    }
    (pages, others)
}

#[derive(Clone)]
pub struct EnhancedContentAPI {
    client: Arc<GitHubClient>,
    /// Tree listings GitHub cut short.
    truncated_listings: Arc<std::sync::atomic::AtomicU64>,
    /// The markdown files of the last tree listing that are no pages.
    left_out: Arc<std::sync::Mutex<Option<Vec<String>>>>,
}

impl EnhancedContentAPI {
    pub fn new(client: Arc<GitHubClient>) -> Self {
        Self {
            client,
            truncated_listings: Arc::default(),
            left_out: Arc::default(),
        }
    }

    /// The configured GitHub source prefixes (e.g. `mainKnowledgeGraph/pages`,
    /// `workingGraph/pages`). The sync strips these to derive a page's
    /// vault-relative identity (ADR-2040 §V1).
    pub fn base_paths(&self) -> &[String] {
        self.client.base_paths()
    }

    /// How many tree listings GitHub has cut short so far.
    pub(crate) fn truncated_listings(&self) -> u64 {
        self.truncated_listings
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The markdown files that the last tree listing knew of and did not return.
    pub(crate) fn files_left_out(&self) -> Option<Vec<String>> {
        let left_out = self.left_out.lock().unwrap_or_else(|e| e.into_inner());
        left_out.clone()
    }

    /// `owner/repo@branch` — how the GitHub corpus source identifies itself in
    /// telemetry and in the persisted sync-source identity.
    pub(crate) fn location(&self) -> String {
        format!(
            "{}/{}@{}",
            self.client.owner(),
            self.client.repo(),
            self.client.branch()
        )
    }

    /// Where the file at `path` of the configured branch is read from.
    pub(crate) fn download_url(&self, path: &str) -> String {
        raw_download_url(
            self.client.owner(),
            self.client.repo(),
            self.client.branch(),
            path,
        )
    }

    /// List all markdown files using GitHub's Git Trees API (single API call).
    /// Returns all .md files under the configured base_path with their SHA hashes.
    /// This replaces the recursive Contents API approach that required one call per directory.
    pub async fn list_markdown_files_via_tree(
        &self,
    ) -> VisionClawResult<Vec<GitHubFileBasicMetadata>> {
        let branch = self.client.branch();

        // Git Trees API with recursive=1 returns the entire tree in one call
        let tree_url = format!(
            "https://api.github.com/repos/{}/{}/git/trees/{}?recursive=1",
            self.client.owner(),
            self.client.repo(),
            branch
        );

        info!(
            "list_markdown_files_via_tree: Fetching tree from: {}",
            tree_url
        );

        let response = self
            .client
            .client()
            .get(&tree_url)
            .header("Authorization", format!("Bearer {}", self.client.token()))
            .header("Accept", "application/vnd.github+json")
            .send()
            .await?;

        let status = response.status();
        if !status.is_success() {
            let error_text = response.text().await?;
            error!(
                "list_markdown_files_via_tree: GitHub API error ({}): {}",
                status, error_text
            );
            return Err(format!("GitHub Trees API error ({}): {}", status, error_text).into());
        }

        let tree_data: Value = response.json().await?;
        let truncated = tree_data["truncated"].as_bool().unwrap_or(false);
        if truncated {
            self.truncated_listings
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            warn!("list_markdown_files_via_tree: Tree response was truncated - some files may be missing");
        }

        let tree = tree_data["tree"]
            .as_array()
            .ok_or("GitHub Trees API returned no tree array")?;

        info!(
            "list_markdown_files_via_tree: Tree contains {} entries",
            tree.len()
        );

        let (pages, left_out) = split_tree(tree, self.client.base_paths());
        let mut markdown_files = Vec::new();

        for (entry_path, entry) in pages {
            let sha = entry["sha"].as_str().unwrap_or("").to_string();
            let size = entry["size"].as_u64().unwrap_or(0);

            // Extract filename from path
            let name = entry_path
                .rsplit('/')
                .next()
                .unwrap_or(entry_path)
                .to_string();

            // Construct download URL from path. The path is percent-encoded
            // per segment: a filename may contain a literal `%`, which an
            // unescaped interpolation turns into a bogus escape (400) or a
            // different path (404). See `encode_repo_path`.
            let download_url = self.download_url(entry_path);

            markdown_files.push(GitHubFileBasicMetadata {
                name,
                path: entry_path.to_string(),
                sha,
                size,
                download_url,
            });
        }

        info!(
            "list_markdown_files_via_tree: Found {} markdown files under sources {:?}",
            markdown_files.len(),
            self.client.base_paths()
        );
        *self.left_out.lock().unwrap_or_else(|e| e.into_inner()) = Some(left_out);
        Ok(markdown_files)
    }

    pub fn list_markdown_files<'a>(
        &'a self,
        path: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = VisionClawResult<Vec<GitHubFileBasicMetadata>>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move { self.list_markdown_files_impl(path).await })
    }

    async fn list_markdown_files_impl(
        &self,
        path: &str,
    ) -> VisionClawResult<Vec<GitHubFileBasicMetadata>> {
        let mut all_markdown_files = Vec::new();

        // GitHub Contents API returns all items in a single response (no pagination).
        // per_page/page params are ignored by this endpoint.
        let contents_url = GitHubClient::get_contents_url(&self.client, path).await;

        debug!("list_markdown_files: Fetching from: {}", contents_url);

        let response = self
            .client
            .client()
            .get(&contents_url)
            .header("Authorization", format!("Bearer {}", self.client.token()))
            .header("Accept", "application/vnd.github+json")
            .send()
            .await?;

        let status = response.status();
        debug!("list_markdown_files: Response status: {}", status);

        if !status.is_success() {
            let error_text = response.text().await?;
            error!(
                "list_markdown_files: GitHub API error for path '{}' ({}): {}",
                path, status, error_text
            );
            return Err(format!(
                "GitHub API error listing files for '{}' ({}): {}",
                path, status, error_text
            )
            .into());
        }

        let files: Vec<Value> = response.json().await?;
        info!(
            "list_markdown_files: Received {} items from GitHub for path '{}'",
            files.len(),
            path
        );

        for file in files {
            let file_type = file["type"].as_str().unwrap_or("unknown");
            let file_name = file["name"].as_str().unwrap_or("unnamed");

            if file_type == "file" && file_name.ends_with(".md") {
                debug!("list_markdown_files: Found markdown file: {}", file_name);
                all_markdown_files.push(GitHubFileBasicMetadata {
                    name: file_name.to_string(),
                    path: file["path"].as_str().unwrap_or("").to_string(),
                    sha: file["sha"].as_str().unwrap_or("").to_string(),
                    size: file["size"].as_u64().unwrap_or(0),
                    download_url: file["download_url"].as_str().unwrap_or("").to_string(),
                });
            } else if file_type == "dir" {
                let dir_path = file["path"].as_str().unwrap_or("");

                // Skip furniture, backup and app-config directories: the one ingest rule
                // (ADR-2040 D6), the same one the local walk prunes with.
                if visionclaw_domain::vault::is_repo_path_excluded_from_ingest(
                    dir_path,
                    self.client.base_paths(),
                ) {
                    debug!(
                        "list_markdown_files: Skipping excluded directory: {}",
                        dir_path
                    );
                    continue;
                }

                debug!(
                    "list_markdown_files: Recursively processing directory: {}",
                    dir_path
                );

                match self.list_markdown_files(dir_path).await {
                    Ok(mut subdir_files) => {
                        let count = subdir_files.len();
                        debug!(
                            "list_markdown_files: Found {} files in subdirectory {}",
                            count, dir_path
                        );
                        all_markdown_files.append(&mut subdir_files);
                    }
                    Err(e) => {
                        warn!(
                            "list_markdown_files: Failed to process subdirectory {}: {}",
                            dir_path, e
                        );
                    }
                }
            }
        }

        info!(
            "list_markdown_files: Found {} markdown files total for path '{}'",
            all_markdown_files.len(),
            path
        );
        Ok(all_markdown_files)
    }

    pub async fn fetch_file_content(&self, download_url: &str) -> VisionClawResult<String> {
        let url = credentialed_url(download_url)?;
        // The path only: a private repository's URL carries a token in its query.
        debug!("Fetching file content from: {}", url.path());
        let response = self
            .client
            .content_client()
            .get(url)
            .header("Authorization", format!("Bearer {}", self.client.token()))
            .send()
            .await?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await?;
            return Err(format!("Failed to fetch file content ({status}): {error_text}").into());
        }

        Ok(response.text().await?)
    }

    /// Commit history for `paths` (full repository paths, the listing's form) on the configured
    /// branch, through batched GraphQL `history` queries, four in flight. A failed or timed-out
    /// batch, a non-200 reply and a 200 reply carrying only GraphQL `errors` (a rate limit, for
    /// example) are all skipped with a warning; the batch's pages get no history this sync, and
    /// nothing here fails the sync.
    pub async fn commit_history(
        &self,
        paths: &[String],
    ) -> crate::services::corpus_source::HistoryMap {
        use crate::services::corpus_source::history::{
            github_history_query, graphql_errors, parse_github_history, GRAPHQL_BATCH,
        };
        use futures::stream::{self, StreamExt};

        let batches: Vec<Vec<String>> = paths
            .chunks(GRAPHQL_BATCH)
            .map(<[String]>::to_vec)
            .collect();
        let total = batches.len();
        let results: Vec<_> = stream::iter(batches)
            .map(|batch: Vec<String>| {
                let client = Arc::clone(&self.client);
                async move {
                    let query = github_history_query(
                        client.owner(),
                        client.repo(),
                        client.branch(),
                        &batch,
                    );
                    let sent = client
                        .client()
                        .post("https://api.github.com/graphql")
                        .header("Authorization", format!("Bearer {}", client.token()))
                        .header("Accept", "application/vnd.github+json")
                        .timeout(std::time::Duration::from_secs(60))
                        .json(&serde_json::json!({ "query": query }))
                        .send()
                        .await;
                    // Every failure below takes the same rule: warn, and the batch's pages get
                    // no history this sync (they are read again when next rebuilt).
                    let body: Option<Value> = match sent {
                        Ok(r) if r.status().is_success() => match r.json().await {
                            Ok(b) => Some(b),
                            Err(e) => {
                                warn!("commit history batch: unreadable GraphQL reply: {}", e);
                                None
                            }
                        },
                        Ok(r) => {
                            warn!("commit history batch: GitHub GraphQL status {}", r.status());
                            None
                        }
                        Err(e) => {
                            warn!("commit history batch failed: {}", e);
                            None
                        }
                    };
                    let Some(body) = body else {
                        return Default::default();
                    };
                    match parse_github_history(&body, &batch) {
                        Ok(history) => {
                            if let Some(errors) = graphql_errors(&body) {
                                warn!(
                                    "commit history batch: partial reply, {} of {} paths: {}",
                                    history.len(),
                                    batch.len(),
                                    errors
                                );
                            }
                            history
                        }
                        Err(e) => {
                            warn!("commit history batch: {}", e);
                            Default::default()
                        }
                    }
                }
            })
            .buffer_unordered(4)
            .collect()
            .await;
        let mut out = crate::services::corpus_source::HistoryMap::new();
        for part in results {
            out.extend(part);
        }
        info!(
            "Commit history: {} of {} pages from {} GraphQL batches",
            out.len(),
            paths.len(),
            total
        );
        out
    }

    pub async fn get_file_content_last_modified(
        &self,
        file_path: &str,
        check_actual_changes: bool,
    ) -> VisionClawResult<DateTime<Utc>> {
        // A RAW repository path. It is passed as a query parameter below, which
        // reqwest percent-encodes itself — encoding it here would double-encode.
        let repo_path = GitHubClient::get_full_path(&self.client, file_path).await;

        let commits_url = format!(
            "https://api.github.com/repos/{}/{}/commits",
            self.client.owner(),
            self.client.repo()
        );

        debug!("Fetching commits for path: {}", repo_path);

        let response = self
            .client
            .client()
            .get(&commits_url)
            .header("Authorization", format!("Bearer {}", self.client.token()))
            .header("Accept", "application/vnd.github+json")
            .query(&[
                ("path", repo_path.as_str()),
                ("ref", self.client.branch()),
                ("per_page", if check_actual_changes { "10" } else { "1" }),
            ])
            .send()
            .await?;

        if !response.status().is_success() {
            let error_text = response.text().await?;
            return Err(format!("GitHub API error: {}", error_text).into());
        }

        let commits: Vec<Value> = response.json().await?;

        if commits.is_empty() {
            return Err(format!("No commit history found for {}", file_path).into());
        }

        if !check_actual_changes {
            return self.extract_commit_date(&commits[0]);
        }

        for commit in &commits {
            let sha = commit["sha"].as_str().ok_or("Missing commit SHA")?;

            if self.was_file_modified_in_commit(sha, &repo_path).await? {
                debug!("File was actually modified in commit: {}", sha);
                return self.extract_commit_date(commit);
            } else {
                debug!(
                    "File was not modified in commit: {} (likely a merge commit)",
                    sha
                );
            }
        }

        warn!("No actual content changes found in recent commits, using oldest available");
        self.extract_commit_date(&commits[commits.len() - 1])
    }

    async fn was_file_modified_in_commit(
        &self,
        commit_sha: &str,
        file_path: &str,
    ) -> VisionClawResult<bool> {
        let commit_url = format!(
            "https://api.github.com/repos/{}/{}/commits/{}",
            self.client.owner(),
            self.client.repo(),
            commit_sha
        );

        debug!("Checking commit {} for file changes", commit_sha);

        let response = self
            .client
            .client()
            .get(&commit_url)
            .header("Authorization", format!("Bearer {}", self.client.token()))
            .header("Accept", "application/vnd.github+json")
            .send()
            .await?;

        if !response.status().is_success() {
            let error_text = response.text().await?;
            warn!("Failed to get commit details: {}", error_text);

            return Ok(true);
        }

        let commit_data: Value = response.json().await?;

        if let Some(files) = commit_data["files"].as_array() {
            for file in files {
                if let Some(filename) = file["filename"].as_str() {
                    // Namespace decode (ADR-2040 §V1): a vault page may be
                    // addressed by its folder path while the commit still names
                    // the legacy encoded file, or vice versa. Both `%2F` and
                    // `___` decode to `/`.
                    let decoded = file_path.replace("%2F", "/").replace("___", "/");
                    if filename == file_path
                        || filename.ends_with(&format!("/{}", file_path))
                        || filename == decoded
                        || filename.ends_with(&format!("/{}", decoded))
                    {
                        let additions = file["additions"].as_u64().unwrap_or(0);
                        let deletions = file["deletions"].as_u64().unwrap_or(0);
                        let changes = file["changes"].as_u64().unwrap_or(0);

                        debug!(
                            "File {} in commit {}: +{} -{} (total: {} changes)",
                            filename, commit_sha, additions, deletions, changes
                        );

                        return Ok(changes > 0);
                    }
                }
            }
        }

        Ok(false)
    }

    fn extract_commit_date(&self, commit: &Value) -> VisionClawResult<DateTime<Utc>> {
        let date_str = commit["commit"]["committer"]["date"]
            .as_str()
            .or_else(|| commit["commit"]["author"]["date"].as_str())
            .ok_or("No commit date found")?;

        DateTime::parse_from_rfc3339(date_str)
            .map(|dt| dt.with_timezone(&Utc))
            .map_err(|e| format!("Failed to parse date {}: {}", date_str, e).into())
    }

    pub async fn get_file_metadata_extended(
        &self,
        file_path: &str,
    ) -> VisionClawResult<ExtendedFileMetadata> {
        let repo_path = GitHubClient::get_full_path(&self.client, file_path).await;

        let contents_url = contents_url(
            self.client.owner(),
            self.client.repo(),
            &repo_path,
            Some(self.client.branch()),
        );

        let response = self
            .client
            .client()
            .get(&contents_url)
            .header("Authorization", format!("Bearer {}", self.client.token()))
            .header("Accept", "application/vnd.github+json")
            .send()
            .await?;

        if !response.status().is_success() {
            let error_text = response.text().await?;
            return Err(format!("Failed to get file metadata: {}", error_text).into());
        }

        let content_data: Value = response.json().await?;

        let last_content_modified = match self.get_file_content_last_modified(file_path, true).await
        {
            Ok(date) => date,
            Err(e) => {
                debug!(
                    "Could not get commit history for {}: {}. Using current time.",
                    file_path, e
                );
                time::now()
            }
        };

        Ok(ExtendedFileMetadata {
            name: content_data["name"].as_str().unwrap_or("").to_string(),
            path: content_data["path"].as_str().unwrap_or("").to_string(),
            sha: content_data["sha"].as_str().unwrap_or("").to_string(),
            size: content_data["size"].as_u64().unwrap_or(0),
            download_url: content_data["download_url"]
                .as_str()
                .unwrap_or("")
                .to_string(),
            last_content_modified,
            file_type: content_data["type"].as_str().unwrap_or("file").to_string(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct ExtendedFileMetadata {
    pub name: String,
    pub path: String,
    pub sha: String,
    pub size: u64,
    pub download_url: String,
    pub last_content_modified: DateTime<Utc>,
    pub file_type: String,
}

#[cfg(test)]
mod credential_tests {
    use super::*;
    use crate::config::AppFullSettings;
    use crate::services::github::config::GitHubConfig;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn api() -> EnhancedContentAPI {
        let config = GitHubConfig {
            token: "test-token".into(),
            owner: "o".into(),
            repo: "r".into(),
            base_path: "pages".into(),
            base_paths: vec!["pages".into()],
            branch: "main".into(),
            rate_limit: false,
            version: "v3".into(),
        };
        let settings = Arc::new(tokio::sync::RwLock::new(AppFullSettings::default()));
        EnhancedContentAPI::new(Arc::new(GitHubClient::new(config, settings).await.unwrap()))
    }

    /// `download_url` is a value in a reply, and the token goes with the
    /// request: another host must not even be connected to.
    #[tokio::test]
    async fn the_token_is_not_sent_to_a_host_named_by_a_reply() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let api = api().await;
        for url in [
            format!("http://{address}/page.md"),
            format!("http://raw.githubusercontent.com@{address}/page.md"),
            format!("https://{address}/page.md"),
        ] {
            tokio::select! {
                _ = listener.accept() => panic!("{url} was connected to"),
                got = api.fetch_file_content(&url) => assert!(got.is_err(), "{url}"),
            }
        }
    }

    #[test]
    fn only_githubs_own_addresses_are_where_the_token_is_attached() {
        for url in [
            "https://raw.githubusercontent.com/o/r/main/pages/A%20B.md?token=t",
            "https://api.github.com/repos/o/r/contents/A.md?ref=main",
            "https://RAW.githubusercontent.com:443/o/r/main/A.md",
        ] {
            assert!(credentialed_url(url).is_ok(), "{url}");
        }
        assert!(credentialed_url(&raw_download_url("o", "r", "main", "A.md")).is_ok());
        for url in [
            "http://raw.githubusercontent.com/o/r/main/A.md",
            "https://raw.githubusercontent.com.example.org/A.md",
            "https://example.org/raw.githubusercontent.com/A.md",
            "https://raw.githubusercontent.com@example.org/A.md",
            "https://user:pw@raw.githubusercontent.com/A.md",
            "https://raw.githubusercontent.com:8443/A.md",
            "https://raw.githubusercontent.com./A.md",
            "https://github.com/o/r/raw/main/A.md",
            "https://169.254.169.254/latest",
            "file:///etc/hosts",
            "//raw.githubusercontent.com/A.md",
            "",
        ] {
            assert!(credentialed_url(url).is_err(), "{url}");
        }
        let error = credentialed_url("https://example.org/A.md?token=secret").unwrap_err();
        assert!(!error.contains("secret"), "{error}");
    }

    #[tokio::test]
    async fn a_redirect_is_not_followed_with_the_token() {
        let first = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let second = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let to = second.local_addr().unwrap();
        let url = format!("http://{}/page.md", first.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut stream, _) = first.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf).await.unwrap();
            let reply = format!(
                "HTTP/1.1 302 Found\r\nlocation: http://{to}/x\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
            );
            stream.write_all(reply.as_bytes()).await.unwrap();
        });
        let api = api().await;
        let request = api
            .client
            .content_client()
            .get(&url)
            .bearer_auth("test-token");
        tokio::select! {
            _ = second.accept() => panic!("the redirect was followed"),
            got = request.send() => assert_eq!(got.unwrap().status(), 302),
        }
    }
}

#[cfg(test)]
mod tree_tests {
    use super::split_tree;

    #[test]
    fn what_is_no_page_is_named_and_not_listed() {
        let entry = |path: &str, kind: &str| serde_json::json!({"path": path, "type": kind});
        let tree = [
            entry("knowledge/A.md", "blob"),
            entry("knowledge/Folder.md", "tree"),
            entry("knowledge/a.png", "blob"),
            entry("knowledge/B.MD", "blob"),
            entry("working/journals/2026-12-24.md", "blob"),
            entry("private/Plan.md", "blob"),
        ];
        let split = |bases: &[&str]| {
            let bases: Vec<String> = bases.iter().map(|b| b.to_string()).collect();
            let (pages, others) = split_tree(&tree, &bases);
            let pages: Vec<String> = pages.iter().map(|(path, _)| path.to_string()).collect();
            (pages, others)
        };
        let (pages, others) = split(&["knowledge", "/working/"]);
        assert_eq!(pages, ["knowledge/A.md"]);
        assert_eq!(
            others,
            [
                "knowledge/B.MD",
                "working/journals/2026-12-24.md",
                "private/Plan.md"
            ]
        );
        assert!(split(&["/"]).0.contains(&"private/Plan.md".to_string()));
    }
}
