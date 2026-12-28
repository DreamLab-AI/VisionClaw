//! GitHubPRService — Creates GitHub branches, commits, and pull requests
//! for agent-proposed ontology changes.
//!
//! Agents inside the container are authorized to write directly to GitHub.
//! This service uses the GitHub REST API (via reqwest) to:
//! 1. Get the base branch SHA
//! 2. Create a blob with the markdown content
//! 3. Create a tree with the file change
//! 4. Create a commit
//! 5. Create a branch reference
//! 6. Open a pull request
//!
//! Notes are per-user — each user's agents write to their own path namespace.

use crate::types::ontology_tools::AgentContext;
use log::{info, warn};
use reqwest::header::{ACCEPT, AUTHORIZATION, USER_AGENT};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::env;

const DEFAULT_API_BASE: &str = "https://api.github.com";

/// How long one GitHub call may take, end to end, before it is abandoned
/// (before, the client had no timeout, so a
/// connection GitHub accepted and never answered kept the elevation actor's
/// drive busy and the case `applying` until a restart). The same 30 s the
/// repository's GitHub content client uses (`services::github::api`).
pub const GITHUB_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// How long connecting to GitHub may take.
pub const GITHUB_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// The HTTP client every call of this service uses, with the timeouts above.
fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(GITHUB_REQUEST_TIMEOUT)
        .connect_timeout(GITHUB_CONNECT_TIMEOUT)
        .build()
        // Fails only where `reqwest::Client::new()` (used here before) panics
        // too: the TLS backend cannot be initialised.
        .expect("the GitHub HTTP client could not be built")
}

/// A failed GitHub call as the caller records it: a timeout says so, and
/// the application that made the call fails with that reason.
fn github_err(what: &str, e: reqwest::Error) -> String {
    if e.is_timeout() {
        format!(
            "{what}: GitHub did not answer within {} s (timed out)",
            GITHUB_REQUEST_TIMEOUT.as_secs()
        )
    } else {
        format!("{what}: {e}")
    }
}

/// Who a pull request belongs to: its branch is derived from this alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrOwner {
    /// A governance case (its full case id, generation suffix included).
    Case(String),
}

/// Why no pull request is reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrError {
    /// The base branch already has a page for the subject. Nothing was written.
    PageExists(String),
    /// GitHub could not be read, or did not take a write for a reason that can
    /// pass. The same call can be made again: what an earlier one left (objects,
    /// the branch, the pull request) is found or does no harm.
    Unavailable(String),
    /// Anything else.
    Failed(String),
}

impl std::fmt::Display for PrError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PrError::PageExists(why) | PrError::Unavailable(why) | PrError::Failed(why) => {
                f.write_str(why)
            }
        }
    }
}

/// A call that got no usable answer: not sent, timed out or unreadable.
fn unanswered(what: &str, e: reqwest::Error) -> PrError {
    PrError::Unavailable(github_err(what, e))
}

/// A write GitHub answered with `status`. A server fault, a rate limit, or a
/// refusal of access (`401`, `403`, and the `404` GitHub gives a token that may
/// not write) can pass; anything else is about what was sent.
fn refused_write(what: &str, status: reqwest::StatusCode, body: &str) -> PrError {
    let why = format!("{what} failed ({status}): {body}");
    match status.as_u16() {
        401 | 403 | 404 | 408 | 429 => PrError::Unavailable(why),
        _ if status.is_server_error() => PrError::Unavailable(why),
        _ => PrError::Failed(why),
    }
}

/// Longest id carried verbatim in a branch name.
const MAX_VERBATIM_ID_BYTES: usize = 100;
/// Longest readable label kept in a hashed branch name.
const MAX_LABEL_BYTES: usize = 60;

impl PrOwner {
    fn id(&self) -> &str {
        match self {
            PrOwner::Case(id) => id,
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            PrOwner::Case(_) => "case",
        }
    }

    /// The git branch of this owner. Pure.
    ///
    /// `ontology/<kind>/<id>` when the id is plain enough to be a valid ref
    /// component as it stands (ASCII, no `/`, at most 100 bytes); otherwise
    /// `ontology/<kind>-h/<sanitised label>-<first 16 hex of sha256(id)>`,
    /// which stays unique per owner through the digest.
    pub fn branch(&self) -> String {
        let id = self.id();
        let kind = self.kind();
        let direct = format!("ontology/{kind}/{id}");
        if id.len() <= MAX_VERBATIM_ID_BYTES && !id.contains('/') && is_valid_git_ref(&direct) {
            return direct;
        }
        let digest = hex::encode(Sha256::digest(id.as_bytes()));
        format!(
            "ontology/{kind}-h/{}-{}",
            sanitise_label(id, MAX_LABEL_BYTES),
            &digest[..16]
        )
    }

    /// The commit-message trailer line naming this owner.
    fn trailer(&self) -> String {
        let label = match self {
            PrOwner::Case(_) => "Case",
        };
        let id: String = self
            .id()
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        format!("{label}: {id}")
    }
}

/// Keep `[A-Za-z0-9._-]`, map the rest to `-`, collapse `..`, cut to
/// `max_bytes`, and make the result a safe leading ref-component fragment:
/// no leading `.` or `-`, no trailing `.`, no `.lock` suffix, never empty.
fn sanitise_label(id: &str, max_bytes: usize) -> String {
    let mut s: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    while s.contains("..") {
        s = s.replace("..", ".");
    }
    s.truncate(max_bytes);
    loop {
        let trimmed = s
            .trim_start_matches(|c| c == '.' || c == '-')
            .trim_end_matches('.');
        let trimmed = trimmed.strip_suffix(".lock").unwrap_or(trimmed);
        if trimmed.len() == s.len() {
            break;
        }
        s = trimmed.to_string();
    }
    if s.is_empty() {
        s.push_str("id");
    }
    s
}

/// `git check-ref-format` for a full branch name (without `refs/heads/`),
/// additionally restricted to printable ASCII.
fn is_valid_git_ref(name: &str) -> bool {
    if name.is_empty() || name == "@" || name.ends_with('/') || name.ends_with('.') {
        return false;
    }
    if name.contains("..") || name.contains("@{") || name.contains("//") {
        return false;
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_graphic() && !matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\'))
    {
        return false;
    }
    name.split('/')
        .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
}

/// Whether a commit message ends with the owner's trailer line and then the
/// digest line of the draft.
fn is_own_message(message: &str, trailer: &str, draft_line: &str) -> bool {
    let mut tail = message.lines().rev();
    tail.next() == Some(draft_line) && tail.next() == Some(trailer)
}

/// Percent-encode each `/`-separated segment of a ref path.
fn encode_path(path: &str) -> String {
    path.split('/')
        .map(|seg| urlencoding::encode(seg).into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

#[derive(Clone)]
pub struct GitHubPRService {
    token: String,
    owner: String,
    repo: String,
    base_branch: String,
    api_base: String,
    client: reqwest::Client,
}

#[derive(Debug, Serialize)]
struct CreateBlobRequest {
    content: String,
    encoding: String,
}

#[derive(Debug, Deserialize)]
struct BlobResponse {
    sha: String,
}

#[derive(Debug, Serialize)]
struct CreateTreeRequest {
    base_tree: String,
    tree: Vec<TreeEntry>,
}

#[derive(Debug, Serialize)]
struct TreeEntry {
    path: String,
    mode: String,
    #[serde(rename = "type")]
    entry_type: String,
    sha: String,
}

#[derive(Debug, Deserialize)]
struct TreeResponse {
    sha: String,
}

#[derive(Debug, Serialize)]
struct CreateCommitRequest {
    message: String,
    tree: String,
    parents: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct CommitResponse {
    sha: String,
}

#[derive(Debug, Serialize)]
struct CreateRefRequest {
    #[serde(rename = "ref")]
    ref_name: String,
    sha: String,
}

#[derive(Debug, Serialize)]
struct CreatePRRequest {
    title: String,
    body: String,
    head: String,
    base: String,
    labels: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
struct PRResponse {
    html_url: String,
    // Required: a create-PR response without `number` is treated as malformed.
    #[allow(dead_code)]
    number: u64,
}

#[derive(Debug, Deserialize)]
struct CommitInfo {
    message: String,
}

#[derive(Debug, Deserialize)]
struct PrHead {
    #[serde(rename = "ref")]
    ref_name: String,
    sha: String,
}

/// One entry of `GET pulls`.
#[derive(Debug, Deserialize)]
struct PrListItem {
    html_url: String,
    number: u64,
    #[serde(default)]
    merged_at: Option<String>,
    head: PrHead,
}

/// One entry of `GET pulls/{n}/commits`.
#[derive(Debug, Deserialize)]
struct PrCommit {
    commit: CommitInfo,
}

#[derive(Debug, Deserialize)]
struct RefResponse {
    object: RefObject,
}

#[derive(Debug, Deserialize)]
struct RefObject {
    sha: String,
}

/// Terminal-or-open git state of an opened PR (GOV-2 merge detection).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrState {
    /// Still open — keep polling.
    Open,
    /// Merged — the elevation committed to the corpus (the terminal success).
    Merged,
    /// Closed without merging — the elevation was abandoned.
    ClosedUnmerged,
}

/// GitHub `GET /pulls/{n}` projection: enough to classify [`PrState`].
#[derive(Debug, Deserialize)]
struct PrStateResponse {
    state: String,
    #[serde(default)]
    merged_at: Option<String>,
    #[serde(default)]
    merged: Option<bool>,
}

impl GitHubPRService {
    pub fn new() -> Self {
        let token = crate::services::github::config::github_token_from_env().unwrap_or_default();
        let owner = env::var("GITHUB_OWNER")
            .or_else(|_| env::var("GITHUB_REPO_OWNER"))
            .unwrap_or_else(|_| {
                warn!("Neither GITHUB_OWNER nor GITHUB_REPO_OWNER set in .env");
                String::new()
            });
        let repo = env::var("GITHUB_REPO")
            .or_else(|_| env::var("GITHUB_REPO_NAME"))
            .unwrap_or_else(|_| {
                warn!("Neither GITHUB_REPO nor GITHUB_REPO_NAME set in .env");
                String::new()
            });
        let base_branch = env::var("GITHUB_BRANCH")
            .or_else(|_| env::var("GITHUB_BASE_BRANCH"))
            .unwrap_or_else(|_| "main".to_string());

        Self {
            token,
            owner,
            repo,
            base_branch,
            api_base: DEFAULT_API_BASE.to_string(),
            client: http_client(),
        }
    }

    pub fn with_config(token: String, owner: String, repo: String, base_branch: String) -> Self {
        Self {
            token,
            owner,
            repo,
            base_branch,
            api_base: DEFAULT_API_BASE.to_string(),
            client: http_client(),
        }
    }

    /// Tests: point the service at a fake API root instead of https://api.github.com.
    pub fn with_api_base(mut self, base: impl Into<String>) -> Self {
        self.api_base = base.into().trim_end_matches('/').to_string();
        self
    }

    /// Whether a GitHub write token is configured. GOV-2: the elevation actor
    /// logs loudly (degraded-visible) when this is false, because without it the
    /// merge poll can never resolve a PR to `concept_elevated`.
    pub fn has_github_token() -> bool {
        !crate::services::github::config::github_token_from_env()
            .unwrap_or_default()
            .is_empty()
    }

    /// Extract a PR number from a full html URL (`…/pull/123`) or a bare number
    /// string. Pure — unit-testable without the network.
    pub fn pr_number_from_ref(pr_ref: &str) -> Option<u64> {
        let t = pr_ref.trim();
        if let Ok(n) = t.parse::<u64>() {
            return Some(n);
        }
        if let Some(idx) = t.rfind("/pull/") {
            let tail = &t[idx + "/pull/".len()..];
            let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<u64>() {
                return Some(n);
            }
        }
        // Fallback: last path segment that parses as a number.
        t.rsplit('/').find_map(|seg| seg.parse::<u64>().ok())
    }

    /// Pure classifier from the GitHub PR fields to [`PrState`]. `merged_at`
    /// present (or the `merged` bool true) ⇒ Merged; otherwise a `closed` state
    /// with no merge ⇒ ClosedUnmerged; anything else ⇒ Open. Factored out so the
    /// GOV-2 state transitions are testable without a live GitHub call.
    fn classify_pr_state(state: &str, merged_at: Option<&str>, merged: Option<bool>) -> PrState {
        if merged.unwrap_or(false) || merged_at.is_some() {
            PrState::Merged
        } else if state.eq_ignore_ascii_case("closed") {
            PrState::ClosedUnmerged
        } else {
            PrState::Open
        }
    }

    /// Poll the terminal-or-open git state of a previously opened PR (GOV-2).
    /// Accepts a full html URL (`…/pull/123`) or a bare PR number.
    pub async fn pr_state(&self, pr_ref: &str) -> Result<PrState, String> {
        if self.token.is_empty() {
            return Err(
                "PRIVATE_REPO_GITHUB_PAT not configured — cannot poll PR state".to_string(),
            );
        }
        let number = Self::pr_number_from_ref(pr_ref)
            .ok_or_else(|| format!("cannot extract a PR number from '{}'", pr_ref))?;
        let url = self.api_url(&format!("pulls/{}", number));

        let resp = self
            .client
            .get(&url)
            .headers(self.headers())
            .send()
            .await
            .map_err(|e| github_err("Failed to get PR state", e))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("Get PR state failed ({}): {}", status, body));
        }

        let pr: PrStateResponse = resp
            .json()
            .await
            .map_err(|e| github_err("Failed to parse PR state response", e))?;

        Ok(Self::classify_pr_state(
            &pr.state,
            pr.merged_at.as_deref(),
            pr.merged,
        ))
    }

    fn api_url(&self, path: &str) -> String {
        format!(
            "{}/repos/{}/{}/{}",
            self.api_base, self.owner, self.repo, path
        )
    }

    fn headers(&self) -> reqwest::header::HeaderMap {
        let mut headers = reqwest::header::HeaderMap::new();
        if let Ok(auth_value) = format!("Bearer {}", self.token).parse() {
            headers.insert(AUTHORIZATION, auth_value);
        }
        headers.insert(
            ACCEPT,
            "application/vnd.github+json"
                .parse()
                .expect("static header value is always valid"),
        );
        headers.insert(
            USER_AGENT,
            "VisionClaw-OntologyAgent/1.0"
                .parse()
                .expect("static header value is always valid"),
        );
        headers
    }

    /// Open (or adopt) the pull request of `owner` putting the new page
    /// `content` at `file_path`. Returns the PR html URL.
    ///
    /// The content is a whole file, so nothing is written where a page already
    /// is: before a branch or pull request is made, `file_path` is read on the
    /// base branch at the commit the branch is made from, and only a `404`
    /// counts as absent. `written_elsewhere` is the caller's own reason to say
    /// the subject has a page under another path. Either ends in
    /// [`PrError::PageExists`], except where the page is this owner's own
    /// merged pull request, whose URL is returned.
    ///
    /// The branch is derived from `owner` alone ([`PrOwner::branch`]), so two
    /// owners never share one. Nothing here ever writes to an existing ref: a
    /// branch that already exists is reused only when its tip commit carries
    /// this owner's trailer and the digest of this very draft (an earlier
    /// attempt of the same owner); otherwise the call fails and leaves it be.
    /// An open pull request is adopted only when its head is that branch at
    /// that commit.
    pub async fn open_owned_pull_request(
        &self,
        owner: &PrOwner,
        file_path: &str,
        content: &str,
        title: &str,
        body: &str,
        agent_ctx: &AgentContext,
        written_elsewhere: Option<&str>,
    ) -> Result<String, PrError> {
        if self.token.is_empty() {
            return Err(PrError::Failed(
                "PRIVATE_REPO_GITHUB_PAT not configured — cannot create PR".to_string(),
            ));
        }

        let branch = owner.branch();
        let digest = hex::encode(Sha256::digest(content.as_bytes()));
        let trailer = owner.trailer();
        let draft_line = format!("Draft-SHA256: {digest}");
        info!(
            "Opening ontology PR '{}' for file '{}' on branch '{}'",
            title, file_path, branch
        );

        let tip = self.get_ref_sha_opt(&branch).await?;
        if let Some(tip) = &tip {
            self.verify_own_commit(&branch, tip, &trailer, &draft_line)
                .await?;
            if let Some(url) = self.find_open_pull_request(&branch, tip).await? {
                info!("Adopted ontology PR: {}", url);
                return Ok(url);
            }
        }

        // Nothing of this owner's is waiting for review. A token that may not
        // read the repository would be answered `404` for the page too, so the
        // base ref is read first, with the same token.
        let base_sha = self.get_ref_sha(&self.base_branch).await?;
        let there = self.page_exists(file_path, &base_sha).await?;
        let written = match written_elsewhere {
            _ if there => Some(format!(
                "a page is already at '{file_path}' on the base branch"
            )),
            other => other.map(str::to_string),
        };
        if let Some(why) = written {
            let own = self
                .find_own_merged_pull_request(&branch, &trailer, &draft_line)
                .await?;
            return match own {
                Some(url) => {
                    info!("This case's pull request was already merged: {}", url);
                    Ok(url)
                }
                None => Err(PrError::PageExists(format!(
                    "{why}; no pull request was opened, so it is not written over"
                ))),
            };
        }

        let head_sha = match tip {
            Some(existing) => existing,
            None => {
                let message = format!(
                    "{}\n\nAgent: {} ({})\nUser: {}\nTask: {}\n\n{}\n{}",
                    title,
                    agent_ctx.agent_type,
                    agent_ctx.agent_id,
                    agent_ctx.user_id,
                    agent_ctx.task_description,
                    trailer,
                    draft_line
                );
                match self
                    .create_draft_branch(&branch, &base_sha, file_path, content, &message)
                    .await?
                {
                    Some(created) => created,
                    None => {
                        // Created by someone else between our read and our write:
                        // it is ours only if it carries our draft.
                        let raced = self.get_ref_sha_opt(&branch).await?.ok_or_else(|| {
                            PrError::Unavailable(format!(
                                "branch '{branch}' was reported as existing but cannot be read"
                            ))
                        })?;
                        self.verify_own_commit(&branch, &raced, &trailer, &draft_line)
                            .await?;
                        raced
                    }
                }
            }
        };

        if let Some(url) = self.find_open_pull_request(&branch, &head_sha).await? {
            info!("Adopted ontology PR: {}", url);
            return Ok(url);
        }
        match self.create_pull_request(title, body, &branch).await? {
            Some(url) => {
                info!("Created ontology PR: {}", url);
                Ok(url)
            }
            None => self
                .find_open_pull_request(&branch, &head_sha)
                .await?
                .ok_or_else(|| {
                    PrError::Failed(format!(
                        "PR creation for branch '{branch}' returned 422 but no open PR \
                         on that branch is listed"
                    ))
                }),
        }
    }

    /// The sha a branch points at, or `None` when it does not exist.
    async fn get_ref_sha_opt(&self, branch: &str) -> Result<Option<String>, PrError> {
        let url = self.api_url(&format!("git/ref/heads/{}", encode_path(branch)));
        let resp = self
            .client
            .get(&url)
            .headers(self.headers())
            .send()
            .await
            .map_err(|e| unanswered("Failed to get ref", e))?;

        if resp.status().as_u16() == 404 {
            return Ok(None);
        }
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(PrError::Unavailable(format!(
                "Get ref failed ({}): {}",
                status, body
            )));
        }

        let ref_resp: RefResponse = resp
            .json()
            .await
            .map_err(|e| unanswered("Failed to parse ref response", e))?;

        Ok(Some(ref_resp.object.sha))
    }

    async fn get_ref_sha(&self, branch: &str) -> Result<String, PrError> {
        self.get_ref_sha_opt(branch).await?.ok_or_else(|| {
            PrError::Unavailable(format!(
                "Get ref failed (404): branch '{branch}' does not exist"
            ))
        })
    }

    /// Refuse unless the commit at `sha` is this owner's own earlier attempt:
    /// the message ends with the owner's trailer line followed by the digest
    /// line of this draft.
    async fn verify_own_commit(
        &self,
        branch: &str,
        sha: &str,
        trailer: &str,
        draft_line: &str,
    ) -> Result<(), PrError> {
        let url = self.api_url(&format!("git/commits/{}", encode_path(sha)));
        let resp = self
            .client
            .get(&url)
            .headers(self.headers())
            .send()
            .await
            .map_err(|e| unanswered("Failed to get commit", e))?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(PrError::Unavailable(format!(
                "Get commit failed ({}): {}",
                status, body
            )));
        }
        let commit: CommitInfo = resp
            .json()
            .await
            .map_err(|e| unanswered("Failed to parse commit response", e))?;

        if is_own_message(&commit.message, trailer, draft_line) {
            Ok(())
        } else {
            Err(PrError::Failed(format!(
                "branch '{branch}' exists and does not carry this case's draft; \
                 refusing to overwrite it"
            )))
        }
    }

    /// Whether anything is at `file_path` in the tree of `commit`. Only `404`
    /// says no: any other answer that is not a success is an error.
    async fn page_exists(&self, file_path: &str, commit: &str) -> Result<bool, PrError> {
        let url = self.api_url(&format!(
            "contents/{}?ref={}",
            encode_path(file_path),
            urlencoding::encode(commit)
        ));
        let resp = self
            .client
            .get(&url)
            .headers(self.headers())
            .send()
            .await
            .map_err(|e| unanswered("Failed to read the base branch", e))?;
        match resp.status().as_u16() {
            404 => Ok(false),
            200 => Ok(true),
            status => Err(PrError::Unavailable(format!(
                "Read of '{file_path}' failed ({status})"
            ))),
        }
    }

    /// A merged pull request from `branch` one of whose commits is this owner's
    /// draft (a reviewer may have added commits before merging).
    async fn find_own_merged_pull_request(
        &self,
        branch: &str,
        trailer: &str,
        draft_line: &str,
    ) -> Result<Option<String>, PrError> {
        for pr in self.list_pull_requests(branch, "closed").await? {
            if pr.head.ref_name != branch || pr.merged_at.is_none() {
                continue;
            }
            let url = self.api_url(&format!("pulls/{}/commits?per_page=100", pr.number));
            let resp = self
                .client
                .get(&url)
                .headers(self.headers())
                .send()
                .await
                .map_err(|e| unanswered("Failed to list PR commits", e))?;
            if !resp.status().is_success() {
                return Err(PrError::Unavailable(format!(
                    "List PR commits failed ({})",
                    resp.status()
                )));
            }
            let commits: Vec<PrCommit> = resp
                .json()
                .await
                .map_err(|e| unanswered("Failed to parse PR commits", e))?;
            if commits
                .iter()
                .any(|c| is_own_message(&c.commit.message, trailer, draft_line))
            {
                return Ok(Some(pr.html_url));
            }
        }
        Ok(None)
    }

    /// Blob, tree, commit on top of `base_sha`, then a new ref. `None`
    /// when the ref already exists (422), so the caller can re-read it.
    async fn create_draft_branch(
        &self,
        branch: &str,
        base_sha: &str,
        file_path: &str,
        content: &str,
        message: &str,
    ) -> Result<Option<String>, PrError> {
        let blob_sha = self.create_blob(content).await?;
        let tree_sha = self.create_tree(base_sha, file_path, &blob_sha).await?;
        let commit_sha = self.create_commit(message, &tree_sha, base_sha).await?;
        if self.create_ref(branch, &commit_sha).await? {
            Ok(Some(commit_sha))
        } else {
            Ok(None)
        }
    }

    async fn create_blob(&self, content: &str) -> Result<String, PrError> {
        let url = self.api_url("git/blobs");
        let body = CreateBlobRequest {
            content: content.to_string(),
            encoding: "utf-8".to_string(),
        };

        let resp = self
            .client
            .post(&url)
            .headers(self.headers())
            .json(&body)
            .send()
            .await
            .map_err(|e| unanswered("Failed to create blob", e))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(refused_write("Create blob", status, &body));
        }

        let blob: BlobResponse = resp
            .json()
            .await
            .map_err(|e| unanswered("Failed to parse blob response", e))?;

        Ok(blob.sha)
    }

    async fn create_tree(
        &self,
        base_tree_sha: &str,
        file_path: &str,
        blob_sha: &str,
    ) -> Result<String, PrError> {
        let url = self.api_url("git/trees");
        let body = CreateTreeRequest {
            base_tree: base_tree_sha.to_string(),
            tree: vec![TreeEntry {
                path: file_path.to_string(),
                mode: "100644".to_string(),
                entry_type: "blob".to_string(),
                sha: blob_sha.to_string(),
            }],
        };

        let resp = self
            .client
            .post(&url)
            .headers(self.headers())
            .json(&body)
            .send()
            .await
            .map_err(|e| unanswered("Failed to create tree", e))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(refused_write("Create tree", status, &body));
        }

        let tree: TreeResponse = resp
            .json()
            .await
            .map_err(|e| unanswered("Failed to parse tree response", e))?;

        Ok(tree.sha)
    }

    async fn create_commit(
        &self,
        message: &str,
        tree_sha: &str,
        parent_sha: &str,
    ) -> Result<String, PrError> {
        let url = self.api_url("git/commits");
        let body = CreateCommitRequest {
            message: message.to_string(),
            tree: tree_sha.to_string(),
            parents: vec![parent_sha.to_string()],
        };

        let resp = self
            .client
            .post(&url)
            .headers(self.headers())
            .json(&body)
            .send()
            .await
            .map_err(|e| unanswered("Failed to create commit", e))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(refused_write("Create commit", status, &body));
        }

        let commit: CommitResponse = resp
            .json()
            .await
            .map_err(|e| unanswered("Failed to parse commit response", e))?;

        Ok(commit.sha)
    }

    /// Create a new branch ref. `Ok(false)` when it already exists (422).
    async fn create_ref(&self, branch: &str, sha: &str) -> Result<bool, PrError> {
        let url = self.api_url("git/refs");
        let body = CreateRefRequest {
            ref_name: format!("refs/heads/{}", branch),
            sha: sha.to_string(),
        };

        let resp = self
            .client
            .post(&url)
            .headers(self.headers())
            .json(&body)
            .send()
            .await
            .map_err(|e| unanswered("Failed to create ref", e))?;

        if resp.status().is_success() {
            return Ok(true);
        }
        let status = resp.status();
        if status.as_u16() == 422 {
            return Ok(false);
        }
        let body = resp.text().await.unwrap_or_default();
        Err(refused_write("Create ref", status, &body))
    }

    /// Open a pull request from `head_branch`. `Ok(None)` on 422 (a pull
    /// request for the head may already exist; the caller re-lists).
    async fn create_pull_request(
        &self,
        title: &str,
        body: &str,
        head_branch: &str,
    ) -> Result<Option<String>, PrError> {
        let url = self.api_url("pulls");
        let pr_body = CreatePRRequest {
            title: title.to_string(),
            body: body.to_string(),
            head: head_branch.to_string(),
            base: self.base_branch.clone(),
            labels: Some(vec!["ontology".to_string(), "agent-proposed".to_string()]),
        };

        let resp = self
            .client
            .post(&url)
            .headers(self.headers())
            .json(&pr_body)
            .send()
            .await
            .map_err(|e| unanswered("Failed to create PR", e))?;

        if !resp.status().is_success() {
            let status = resp.status();
            if status.as_u16() == 422 {
                return Ok(None);
            }
            let resp_body = resp.text().await.unwrap_or_default();
            return Err(refused_write("Create PR", status, &resp_body));
        }

        let pr: PRResponse = resp
            .json()
            .await
            .map_err(|e| unanswered("Failed to parse PR response", e))?;

        Ok(Some(pr.html_url))
    }

    /// The open pull request on `branch` whose head is `head_sha`. `None` when
    /// none is open; an error when one is open on any other head.
    async fn list_pull_requests(
        &self,
        branch: &str,
        state: &str,
    ) -> Result<Vec<PrListItem>, PrError> {
        let url = format!(
            "{}?head={}&state={state}",
            self.api_url("pulls"),
            urlencoding::encode(&format!("{}:{}", self.owner, branch))
        );

        let resp = self
            .client
            .get(&url)
            .headers(self.headers())
            .send()
            .await
            .map_err(|e| unanswered("Failed to fetch existing PRs", e))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(PrError::Unavailable(format!(
                "Fetch existing PRs failed ({}): {}",
                status, body
            )));
        }

        resp.json()
            .await
            .map_err(|e| unanswered("Failed to parse PR list response", e))
    }

    async fn find_open_pull_request(
        &self,
        branch: &str,
        head_sha: &str,
    ) -> Result<Option<String>, PrError> {
        let prs = self.list_pull_requests(branch, "open").await?;
        if prs.is_empty() {
            return Ok(None);
        }
        prs.iter()
            .find(|pr| pr.head.ref_name == branch && pr.head.sha == head_sha)
            .map(|pr| Some(pr.html_url.clone()))
            .ok_or_else(|| {
                PrError::Failed(format!(
                    "an open pull request is listed for branch '{branch}' but its head is not \
                     the commit carrying this case's draft; refusing to adopt it"
                ))
            })
    }
}

impl Default for GitHubPRService {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn pr_number_parses_url_and_bare_number() {
        assert_eq!(
            GitHubPRService::pr_number_from_ref("https://github.com/o/r/pull/42"),
            Some(42)
        );
        assert_eq!(GitHubPRService::pr_number_from_ref("42"), Some(42));
        assert_eq!(
            GitHubPRService::pr_number_from_ref("https://github.com/o/r/pull/123#issuecomment-9"),
            Some(123)
        );
        assert_eq!(GitHubPRService::pr_number_from_ref("not-a-url"), None);
    }

    /// GOV-2 state transitions from the GitHub PR fields — the "fake PR-state
    /// source" the merge poll classifies.
    #[test]
    fn classify_pr_state_covers_merged_closed_open() {
        // merged_at present ⇒ Merged (the terminal success).
        assert_eq!(
            GitHubPRService::classify_pr_state("closed", Some("2026-07-10T00:00:00Z"), None),
            PrState::Merged
        );
        // merged bool true ⇒ Merged even without merged_at.
        assert_eq!(
            GitHubPRService::classify_pr_state("closed", None, Some(true)),
            PrState::Merged
        );
        // closed, never merged ⇒ ClosedUnmerged (abandoned).
        assert_eq!(
            GitHubPRService::classify_pr_state("closed", None, Some(false)),
            PrState::ClosedUnmerged
        );
        assert_eq!(
            GitHubPRService::classify_pr_state("closed", None, None),
            PrState::ClosedUnmerged
        );
        // still open ⇒ Open (keep polling).
        assert_eq!(
            GitHubPRService::classify_pr_state("open", None, Some(false)),
            PrState::Open
        );
    }

    // ---- In-process fake GitHub -------------------------------------------------

    use actix_web::{web, App, HttpRequest, HttpResponse, HttpServer};
    use serde_json::{json, Value};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    struct FakePr {
        number: u64,
        head_ref: String,
        head_sha: String,
        url: String,
    }

    #[derive(Default)]
    struct FakeState {
        refs: HashMap<String, String>,
        commits: HashMap<String, String>,
        prs: Vec<FakePr>,
        log: Vec<String>,
        /// The body of every request that had one.
        sent: Vec<Value>,
        counter: u64,
        /// `Some(true)`: the next `POST pulls` registers a PR on the right head
        /// commit and answers 422; `Some(false)`: the same on a different commit.
        race_pr: Option<bool>,
        /// The first read of this branch answers 404 although it exists (it
        /// appeared "meanwhile"); later reads see it.
        hide_ref_once: Option<String>,
        /// `GET pulls` reports this as `head.ref` instead of the real one.
        report_head_ref: Option<String>,
        /// Paths the base branch holds.
        pages: std::collections::HashSet<String>,
        /// Every call answers this status.
        all_status: Option<u16>,
        /// The next call whose log line starts so fails with 502: before it
        /// does anything, or (`true`) after, the answer being lost.
        fail_once: Option<(&'static str, bool)>,
        /// `GET contents` answers this status instead.
        contents_status: Option<u16>,
        /// Pull requests (by number) that were merged.
        merged: std::collections::HashSet<u64>,
    }

    type Shared = Arc<Mutex<FakeState>>;

    impl FakeState {
        fn next(&mut self, prefix: &str) -> String {
            self.counter += 1;
            format!("{prefix}-{}", self.counter)
        }
    }

    fn pr_json(pr: &FakePr) -> Value {
        json!({
            "html_url": pr.url,
            "number": pr.number,
            "head": { "ref": pr.head_ref, "sha": pr.head_sha },
        })
    }

    async fn fake_github(
        req: HttpRequest,
        body: web::Bytes,
        state: web::Data<Shared>,
    ) -> HttpResponse {
        let status = |s: u16| {
            let status = actix_web::http::StatusCode::from_u16(s).unwrap();
            HttpResponse::build(status).json(json!({ "message": "no" }))
        };
        if let Some(all) = state.lock().unwrap().all_status {
            return status(all);
        }
        let path = urlencoding::decode(req.path()).unwrap().into_owned();
        let line = format!(
            "{} {}",
            req.method(),
            path.trim_start_matches("/repos/o/r/")
        );
        let lost = {
            let mut st = state.lock().unwrap();
            match st.fail_once {
                Some((prefix, lost)) if line.starts_with(prefix) => {
                    st.fail_once = None;
                    Some(lost)
                }
                _ => None,
            }
        };
        if lost == Some(false) {
            return status(502);
        }
        let answer = answer(req, body, state).await;
        if lost == Some(true) {
            status(502)
        } else {
            answer
        }
    }

    async fn answer(req: HttpRequest, body: web::Bytes, state: web::Data<Shared>) -> HttpResponse {
        let path = urlencoding::decode(req.path()).unwrap().into_owned();
        let query = urlencoding::decode(req.query_string())
            .unwrap()
            .into_owned();
        let rest = path
            .strip_prefix("/repos/o/r/")
            .unwrap_or(&path)
            .to_string();
        let method = req.method().as_str().to_string();
        let mut st = state.lock().unwrap();
        let line = if query.is_empty() {
            format!("{method} {rest}")
        } else {
            format!("{method} {rest}?{query}")
        };
        st.log.push(line);
        let payload: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        if !payload.is_null() {
            st.sent.push(payload.clone());
        }

        if method == "GET" {
            if let Some(file) = rest.strip_prefix("contents/") {
                if let Some(status) = st.contents_status {
                    let status = actix_web::http::StatusCode::from_u16(status).unwrap();
                    return HttpResponse::build(status).json(json!({ "message": "no" }));
                }
                return if st.pages.contains(file) {
                    HttpResponse::Ok().json(json!({ "type": "file", "path": file }))
                } else {
                    HttpResponse::NotFound().json(json!({ "message": "Not Found" }))
                };
            }
            if let Some(number) = rest
                .strip_prefix("pulls/")
                .and_then(|r| r.strip_suffix("/commits"))
            {
                let number: u64 = number.parse().unwrap();
                let list: Vec<Value> = st
                    .prs
                    .iter()
                    .filter(|p| p.number == number)
                    .filter_map(|p| st.commits.get(&p.head_sha))
                    .map(|m| json!({ "commit": { "message": m } }))
                    .collect();
                return HttpResponse::Ok().json(list);
            }
            if let Some(branch) = rest.strip_prefix("git/ref/heads/") {
                if st.hide_ref_once.as_deref() == Some(branch) {
                    st.hide_ref_once = None;
                    return HttpResponse::NotFound().json(json!({ "message": "Not Found" }));
                }
                return match st.refs.get(branch) {
                    Some(sha) => HttpResponse::Ok().json(json!({ "object": { "sha": sha } })),
                    None => HttpResponse::NotFound().json(json!({ "message": "Not Found" })),
                };
            }
            if let Some(sha) = rest.strip_prefix("git/commits/") {
                return match st.commits.get(sha) {
                    Some(m) => HttpResponse::Ok().json(json!({ "sha": sha, "message": m })),
                    None => HttpResponse::NotFound().json(json!({ "message": "Not Found" })),
                };
            }
            if rest == "pulls" {
                let head = query
                    .split('&')
                    .find_map(|kv| kv.strip_prefix("head=o:"))
                    .unwrap_or("")
                    .to_string();
                let list: Vec<Value> = st
                    .prs
                    .iter()
                    .filter(|p| p.head_ref == head)
                    .filter(|p| query.contains("state=closed") == st.merged.contains(&p.number))
                    .map(|p| {
                        let mut v = pr_json(p);
                        if st.merged.contains(&p.number) {
                            v["merged_at"] = json!("2026-12-28T00:00:00Z");
                        }
                        if let Some(r) = &st.report_head_ref {
                            v["head"]["ref"] = json!(r);
                        }
                        v
                    })
                    .collect();
                return HttpResponse::Ok().json(list);
            }
        }
        if method == "POST" {
            match rest.as_str() {
                "git/blobs" => {
                    let sha = st.next("blob");
                    return HttpResponse::Created().json(json!({ "sha": sha }));
                }
                "git/trees" => {
                    let sha = st.next("tree");
                    return HttpResponse::Created().json(json!({ "sha": sha }));
                }
                "git/commits" => {
                    let sha = st.next("commit");
                    let msg = payload["message"].as_str().unwrap_or("").to_string();
                    st.commits.insert(sha.clone(), msg);
                    return HttpResponse::Created().json(json!({ "sha": sha }));
                }
                "git/refs" => {
                    let name = payload["ref"].as_str().unwrap_or("");
                    let branch = name.strip_prefix("refs/heads/").unwrap_or(name).to_string();
                    if st.refs.contains_key(&branch) {
                        return HttpResponse::UnprocessableEntity()
                            .json(json!({ "message": "Reference already exists" }));
                    }
                    let sha = payload["sha"].as_str().unwrap_or("").to_string();
                    st.refs.insert(branch, sha.clone());
                    return HttpResponse::Created()
                        .json(json!({ "ref": name, "object": { "sha": sha } }));
                }
                "pulls" => {
                    let head = payload["head"].as_str().unwrap_or("").to_string();
                    if let Some(right) = st.race_pr.take() {
                        let sha = if right {
                            st.refs.get(&head).cloned().unwrap_or_default()
                        } else {
                            "someone-elses-commit".to_string()
                        };
                        let number = st.prs.len() as u64 + 1;
                        st.prs.push(FakePr {
                            number,
                            head_ref: head,
                            head_sha: sha,
                            url: format!("https://github.test/o/r/pull/{number}"),
                        });
                        return HttpResponse::UnprocessableEntity()
                            .json(json!({ "message": "A pull request already exists" }));
                    }
                    if st.prs.iter().any(|p| p.head_ref == head) {
                        return HttpResponse::UnprocessableEntity()
                            .json(json!({ "message": "A pull request already exists" }));
                    }
                    let Some(sha) = st.refs.get(&head).cloned() else {
                        return HttpResponse::UnprocessableEntity()
                            .json(json!({ "message": "head invalid" }));
                    };
                    let number = st.prs.len() as u64 + 1;
                    let pr = FakePr {
                        number,
                        head_ref: head,
                        head_sha: sha,
                        url: format!("https://github.test/o/r/pull/{number}"),
                    };
                    let out = pr_json(&pr);
                    st.prs.push(pr);
                    return HttpResponse::Created().json(out);
                }
                _ => {}
            }
        }
        if method == "PATCH" {
            if let Some(branch) = rest.strip_prefix("git/refs/heads/") {
                let sha = payload["sha"].as_str().unwrap_or("").to_string();
                st.refs.insert(branch.to_string(), sha.clone());
                return HttpResponse::Ok().json(json!({ "object": { "sha": sha } }));
            }
        }
        HttpResponse::NotFound().json(json!({ "message": "no such route" }))
    }

    /// Start a fake GitHub on an ephemeral loopback port; returns a service
    /// pointed at it and the shared state.
    fn start_fake() -> (GitHubPRService, Shared) {
        let state: Shared = Arc::new(Mutex::new(FakeState::default()));
        state
            .lock()
            .unwrap()
            .refs
            .insert("main".into(), "base-sha".into());
        let data = web::Data::new(state.clone());
        let server = HttpServer::new(move || {
            App::new()
                .app_data(data.clone())
                .default_service(web::to(fake_github))
        })
        .workers(1)
        .bind(("127.0.0.1", 0))
        .expect("bind fake github");
        let addr = server.addrs()[0];
        actix_rt::spawn(server.run());
        let svc = GitHubPRService::with_config("tok".into(), "o".into(), "r".into(), "main".into())
            .with_api_base(format!("http://{addr}"));
        (svc, state)
    }

    #[actix_rt::test]
    async fn a_page_already_on_the_base_branch_is_not_written_over() {
        let (svc, state) = start_fake();
        let path = "pages/vc-elev-alpha.md".to_string();
        state.lock().unwrap().pages.insert(path);
        let out = apply(&svc, "vc-elev-alpha", "draft alpha").await;
        assert!(out.is_err(), "{out:?}");
        let st = state.lock().unwrap();
        assert!(st.sent.is_empty(), "something was written: {:?}", st.sent);
        assert!(st.prs.is_empty());
        assert_eq!(st.refs.len(), 1);
    }

    async fn apply_elsewhere(
        svc: &GitHubPRService,
        case: &str,
        written: Option<&str>,
    ) -> Result<String, PrError> {
        svc.open_owned_pull_request(
            &PrOwner::Case(case.to_string()),
            &format!("pages/{case}.md"),
            "draft alpha",
            "t",
            "body",
            &ctx("a", "elevation"),
            written,
        )
        .await
    }

    /// Only `404` says there is no page: an error, a rate limit or a refusal
    /// writes nothing and can be tried again.
    #[actix_rt::test]
    async fn an_unread_base_branch_is_not_taken_for_an_absent_page() {
        for status in [200u16, 401, 403, 429, 500, 502] {
            let (svc, state) = start_fake();
            state.lock().unwrap().contents_status = Some(status);
            let out = apply_elsewhere(&svc, "vc-elev-alpha", None).await;
            match out {
                Err(PrError::PageExists(_)) => assert_eq!(status, 200),
                Err(PrError::Unavailable(_)) => assert_ne!(status, 200),
                other => panic!("{status}: {other:?}"),
            }
            assert!(state.lock().unwrap().sent.is_empty(), "{status}");
        }
    }

    #[actix_rt::test]
    async fn a_subject_written_elsewhere_gets_no_pull_request() {
        let (svc, state) = start_fake();
        let out = apply_elsewhere(&svc, "vc-elev-alpha", Some("written")).await;
        assert!(matches!(out, Err(PrError::PageExists(_))), "{out:?}");
        assert!(state.lock().unwrap().sent.is_empty());
    }

    /// The page this case's own merged pull request put there is its result,
    /// with its branch kept or deleted.
    #[actix_rt::test]
    async fn a_page_from_this_cases_merged_pull_request_is_its_own_result() {
        for delete_branch in [false, true] {
            let (svc, state) = start_fake();
            let url = apply(&svc, "vc-elev-alpha", "draft alpha").await.unwrap();
            {
                let mut st = state.lock().unwrap();
                st.merged.insert(1);
                st.pages.insert("pages/vc-elev-alpha.md".into());
                if delete_branch {
                    st.refs.remove(ALPHA_BRANCH);
                }
                st.sent.clear();
            }
            let again = apply(&svc, "vc-elev-alpha", "draft alpha").await;
            assert_eq!(again, Ok(url), "{delete_branch}");
            assert!(state.lock().unwrap().sent.is_empty(), "{delete_branch}");
            // Another draft under the same case name is not that result.
            let other = apply(&svc, "vc-elev-alpha", "another draft").await;
            assert!(other.is_err(), "{other:?}");
        }
    }

    /// Our own open pull request is adopted, and a page that appears on the
    /// base branch after our branch was made still stops the pull request.
    #[actix_rt::test]
    async fn a_retry_meets_its_own_open_pull_request_or_a_page_written_meanwhile() {
        let (svc, state) = start_fake();
        let url = apply(&svc, "vc-elev-alpha", "draft alpha").await.unwrap();
        state
            .lock()
            .unwrap()
            .pages
            .insert("pages/vc-elev-alpha.md".into());
        assert_eq!(apply(&svc, "vc-elev-alpha", "draft alpha").await, Ok(url));

        state.lock().unwrap().prs.clear();
        let again = apply_elsewhere(&svc, "vc-elev-alpha", None).await;
        assert!(matches!(again, Err(PrError::PageExists(_))), "{again:?}");
        assert!(state.lock().unwrap().prs.is_empty());
    }

    /// A failure at any step, with the step done or not, is one that can be
    /// tried again, and the next attempt ends in one branch and one pull
    /// request.
    #[actix_rt::test]
    async fn a_transient_failure_at_any_step_is_retried_to_one_pull_request() {
        let steps = [
            "GET git/ref/heads/ontology",
            "GET git/ref/heads/main",
            "GET contents",
            "POST git/blobs",
            "POST git/trees",
            "POST git/commits",
            "POST git/refs",
            "GET pulls",
            "POST pulls",
        ];
        for step in steps {
            for lost in [false, true] {
                let (svc, state) = start_fake();
                state.lock().unwrap().fail_once = Some((step, lost));
                let first = apply_elsewhere(&svc, "vc-elev-alpha", None).await;
                assert!(
                    matches!(first, Err(PrError::Unavailable(_))),
                    "{step} {lost}: {first:?}"
                );
                let again = apply_elsewhere(&svc, "vc-elev-alpha", None).await;
                assert!(again.is_ok(), "{step} {lost}: {again:?}");
                assert_eq!(state.lock().unwrap().prs.len(), 1, "{step} {lost}");
            }
        }
    }

    /// [`fake`] with every call answered `status`, or (`None`) with nothing
    /// listening.
    pub(crate) fn fake_down(status: Option<u16>) -> (GitHubPRService, impl Fn() -> Vec<Value>) {
        let (service, state) = start_fake();
        state.lock().unwrap().all_status = status;
        let service = match status {
            Some(_) => service,
            None => {
                let free = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
                let addr = free.local_addr().unwrap();
                drop(free);
                service.with_api_base(format!("http://{addr}"))
            }
        };
        (service, move || state.lock().unwrap().sent.clone())
    }

    /// [`start_fake`] for the actors' tests: the service, and what it was sent.
    pub(crate) fn fake() -> (GitHubPRService, impl Fn() -> Vec<Value>) {
        fake_base(&[], None)
    }

    /// [`fake`] whose base branch holds `pages`, or answers a read of it with
    /// `status`.
    pub(crate) fn fake_base(
        pages: &[&str],
        status: Option<u16>,
    ) -> (GitHubPRService, impl Fn() -> Vec<Value>) {
        let (service, state) = start_fake();
        {
            let mut st = state.lock().unwrap();
            st.pages = pages.iter().map(|p| p.to_string()).collect();
            st.contents_status = status;
        }
        (service, move || state.lock().unwrap().sent.clone())
    }

    fn log_of(state: &Shared) -> Vec<String> {
        state.lock().unwrap().log.clone()
    }

    fn clear_log(state: &Shared) {
        state.lock().unwrap().log.clear();
    }

    fn ctx(agent_id: &str, agent_type: &str) -> AgentContext {
        AgentContext {
            agent_id: agent_id.into(),
            agent_type: agent_type.into(),
            task_description: "test task".into(),
            session_id: None,
            confidence: None,
            user_id: "acsp-governance".into(),
        }
    }

    const ALPHA_BRANCH: &str = "ontology/case/vc-elev-alpha";
    const BETA_BRANCH: &str = "ontology/case/vc-elev-beta";

    async fn apply(svc: &GitHubPRService, case: &str, draft: &str) -> Result<String, String> {
        let c = ctx(&format!("elevation-{case}"), "elevation");
        svc.open_owned_pull_request(
            &PrOwner::Case(case.to_string()),
            &format!("pages/{case}.md"),
            draft,
            &format!("feat: {case}"),
            "body",
            &c,
            None,
        )
        .await
        .map_err(|e| e.to_string())
    }

    fn fresh_sequence(branch: &str) -> Vec<String> {
        vec![
            format!("GET git/ref/heads/{branch}"),
            "GET git/ref/heads/main".to_string(),
            format!(
                "GET contents/pages/{}.md?ref=base-sha",
                branch.rsplit('/').next().unwrap()
            ),
            "POST git/blobs".to_string(),
            "POST git/trees".to_string(),
            "POST git/commits".to_string(),
            "POST git/refs".to_string(),
            format!("GET pulls?head=o:{branch}&state=open"),
            "POST pulls".to_string(),
        ]
    }

    #[actix_rt::test]
    async fn two_cases_applied_one_after_the_other_each_get_their_own_branch_and_pull_request() {
        let (svc, state) = start_fake();
        let url_a = apply(&svc, "vc-elev-alpha", "draft alpha").await.unwrap();
        assert_eq!(log_of(&state), fresh_sequence(ALPHA_BRANCH));
        let alpha_tip = state.lock().unwrap().refs[ALPHA_BRANCH].clone();

        clear_log(&state);
        let url_b = apply(&svc, "vc-elev-beta", "draft beta").await.unwrap();
        assert_eq!(log_of(&state), fresh_sequence(BETA_BRANCH));

        assert_ne!(url_a, url_b);
        let st = state.lock().unwrap();
        assert_ne!(st.refs[ALPHA_BRANCH], st.refs[BETA_BRANCH]);
        assert_eq!(
            st.refs[ALPHA_BRANCH], alpha_tip,
            "alpha's branch must not move"
        );
        assert_eq!(st.prs.len(), 2);
        assert!(!st.log.iter().any(|l| l.starts_with("PATCH")));
    }

    #[actix_rt::test]
    async fn a_retry_of_one_case_adopts_its_own_pull_request_and_writes_nothing() {
        let (svc, state) = start_fake();
        let first = apply(&svc, "vc-elev-alpha", "draft alpha").await.unwrap();
        clear_log(&state);
        let second = apply(&svc, "vc-elev-alpha", "draft alpha").await.unwrap();
        assert_eq!(first, second);
        let tip = state.lock().unwrap().refs[ALPHA_BRANCH].clone();
        assert_eq!(
            log_of(&state),
            vec![
                format!("GET git/ref/heads/{ALPHA_BRANCH}"),
                format!("GET git/commits/{tip}"),
                format!("GET pulls?head=o:{ALPHA_BRANCH}&state=open"),
            ]
        );
    }

    #[actix_rt::test]
    async fn a_retry_after_a_crash_before_the_pull_request_opens_only_the_pull_request() {
        let (svc, state) = start_fake();
        apply(&svc, "vc-elev-alpha", "draft alpha").await.unwrap();
        state.lock().unwrap().prs.clear();
        clear_log(&state);
        let url = apply(&svc, "vc-elev-alpha", "draft alpha").await.unwrap();
        assert!(url.ends_with("/pull/1"));
        let writes: Vec<_> = log_of(&state)
            .into_iter()
            .filter(|l| l.starts_with("POST"))
            .collect();
        assert_eq!(writes, vec!["POST pulls".to_string()]);
    }

    fn preload_branch(state: &Shared, branch: &str, message: &str) {
        let mut st = state.lock().unwrap();
        st.commits.insert("pre-existing".into(), message.into());
        st.refs.insert(branch.into(), "pre-existing".into());
    }

    #[actix_rt::test]
    async fn a_branch_that_is_not_this_cases_is_refused_not_overwritten() {
        let digest = hex::encode(Sha256::digest(b"draft alpha"));
        let other_case = format!("t\n\nAgent: x\n\nCase: vc-elev-other\nDraft-SHA256: {digest}");
        let other_draft = "t\n\nAgent: x\n\nCase: vc-elev-alpha\nDraft-SHA256: 00".to_string();
        for message in [
            other_case,
            other_draft,
            "unrelated human commit".to_string(),
        ] {
            let (svc, state) = start_fake();
            preload_branch(&state, ALPHA_BRANCH, &message);
            let err = apply(&svc, "vc-elev-alpha", "draft alpha")
                .await
                .unwrap_err();
            assert!(err.contains(ALPHA_BRANCH), "{err}");
            assert!(err.contains("refusing to overwrite"), "{err}");
            assert!(
                !log_of(&state)
                    .iter()
                    .any(|l| l.starts_with("POST") || l.starts_with("PATCH")),
                "log: {:#?}",
                log_of(&state)
            );
            assert_eq!(state.lock().unwrap().refs[ALPHA_BRANCH], "pre-existing");
        }
    }

    #[actix_rt::test]
    async fn an_open_pull_request_on_another_head_is_not_adopted() {
        // Same branch, different commit.
        let (svc, state) = start_fake();
        state.lock().unwrap().prs.push(FakePr {
            number: 7,
            head_ref: ALPHA_BRANCH.into(),
            head_sha: "some-other-commit".into(),
            url: "https://github.test/o/r/pull/7".into(),
        });
        let err = apply(&svc, "vc-elev-alpha", "draft alpha")
            .await
            .unwrap_err();
        assert!(err.contains("refusing to adopt"), "{err}");
        assert!(!log_of(&state).iter().any(|l| l == "POST pulls"));

        // Same commit, but the listed head.ref is not this branch.
        let (svc, state) = start_fake();
        apply(&svc, "vc-elev-alpha", "draft alpha").await.unwrap();
        state.lock().unwrap().report_head_ref = Some("ontology/case/vc-elev-other".into());
        let err = apply(&svc, "vc-elev-alpha", "draft alpha")
            .await
            .unwrap_err();
        assert!(err.contains("refusing to adopt"), "{err}");
    }

    #[actix_rt::test]
    async fn a_pull_request_created_meanwhile_is_adopted_only_on_this_branch_and_commit() {
        let (svc, state) = start_fake();
        state.lock().unwrap().race_pr = Some(true);
        let url = apply(&svc, "vc-elev-alpha", "draft alpha").await.unwrap();
        assert_eq!(url, "https://github.test/o/r/pull/1");
        let log = log_of(&state);
        assert_eq!(
            &log[log.len() - 3..],
            [
                format!("GET pulls?head=o:{ALPHA_BRANCH}&state=open"),
                "POST pulls".to_string(),
                format!("GET pulls?head=o:{ALPHA_BRANCH}&state=open"),
            ]
        );
        assert!(!log.iter().any(|l| l.starts_with("PATCH")));

        // The PR that appeared meanwhile sits on another commit: refused.
        let (svc, state) = start_fake();
        state.lock().unwrap().race_pr = Some(false);
        let err = apply(&svc, "vc-elev-alpha", "draft alpha")
            .await
            .unwrap_err();
        assert!(err.contains("refusing to adopt"), "{err}");
    }

    #[actix_rt::test]
    async fn a_branch_created_meanwhile_is_reused_only_when_it_carries_this_draft() {
        // Our read sees no branch, then our POST git/refs gets 422 because it
        // exists; the re-read decides.
        let digest = hex::encode(Sha256::digest(b"draft alpha"));
        let own = format!("t\n\nCase: vc-elev-alpha\nDraft-SHA256: {digest}");
        let (svc, state) = start_fake();
        preload_branch(&state, ALPHA_BRANCH, &own);
        state.lock().unwrap().hide_ref_once = Some(ALPHA_BRANCH.into());
        let url = apply(&svc, "vc-elev-alpha", "draft alpha").await.unwrap();
        assert!(url.ends_with("/pull/1"));
        let log = log_of(&state);
        assert!(log.contains(&"POST git/refs".to_string()));
        assert!(!log.iter().any(|l| l.starts_with("PATCH")));
        assert_eq!(state.lock().unwrap().refs[ALPHA_BRANCH], "pre-existing");

        let (svc, state) = start_fake();
        preload_branch(&state, ALPHA_BRANCH, "someone else's commit");
        state.lock().unwrap().hide_ref_once = Some(ALPHA_BRANCH.into());
        let err = apply(&svc, "vc-elev-alpha", "draft alpha")
            .await
            .unwrap_err();
        assert!(err.contains("refusing to overwrite"), "{err}");
        assert!(!log_of(&state)
            .iter()
            .any(|l| l.starts_with("PATCH") || l == "POST pulls"));
        assert_eq!(state.lock().unwrap().refs[ALPHA_BRANCH], "pre-existing");
    }

    /// Independent `git check-ref-format` for a full branch name.
    fn check_ref_format(name: &str) -> Result<(), String> {
        let full = format!("refs/heads/{name}");
        if full.ends_with('/') || full.ends_with('.') || full == "@" {
            return Err("bad ending".into());
        }
        if full.contains("..") || full.contains("@{") || full.contains("//") {
            return Err("forbidden sequence".into());
        }
        for c in full.chars() {
            if c.is_control() || c == ' ' || "~^:?*[\\".contains(c) {
                return Err(format!("forbidden character {c:?}"));
            }
        }
        for comp in full.split('/') {
            if comp.is_empty() || comp.starts_with('.') || comp.ends_with(".lock") {
                return Err(format!("bad component {comp:?}"));
            }
        }
        Ok(())
    }

    #[test]
    fn case_branch_names_are_unique_and_valid_git_refs() {
        let ids: Vec<String> = vec![
            "vc-elev-x".into(),
            "vc-elev-x--2".into(),
            "vc-elev-y".into(),
            "x".repeat(300),
            format!("{}b", "x".repeat(300)),
            "has space".into(),
            "has_space".into(),
            "tilde~caret^colon:q?star*br[ack\\slash".into(),
            "dots..inside".into(),
            "at@{brace".into(),
            "ends.lock".into(),
            ".leading-dot".into(),
            "-leading-dash".into(),
            "trailing.".into(),
            "ctrl\u{7}char".into(),
            "ctrl\u{8}char".into(),
            "naïve-café".into(),
            "naive-cafe".into(),
            "with/slash".into(),
            "@".into(),
            "".into(),
            "....".into(),
            "..".into(),
        ];
        let mut names = Vec::new();
        for id in &ids {
            let b = PrOwner::Case(id.clone()).branch();
            check_ref_format(&b).unwrap_or_else(|e| panic!("{id:?} -> {b:?}: {e}"));
            assert!(b.len() < 200, "{b}");
            names.push(b);
        }
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(
            sorted.len(),
            names.len(),
            "branch names collide: {names:#?}"
        );
        assert_eq!(
            PrOwner::Case("vc-elev-x".into()).branch(),
            "ontology/case/vc-elev-x"
        );
        assert!(PrOwner::Case("a b".into())
            .branch()
            .starts_with("ontology/case-h/"));

        if let Ok(out) = std::process::Command::new("git").arg("--version").output() {
            if out.status.success() {
                for b in &names {
                    let ok = std::process::Command::new("git")
                        .args(["check-ref-format", &format!("refs/heads/{b}")])
                        .status()
                        .unwrap();
                    assert!(ok.success(), "git rejects {b:?}");
                }
            }
        }
    }

    /// A GitHub that accepts the connection and never answers
    /// no longer hangs the caller (before, the elevation actor's drive stayed
    /// `driving` and the case `applying` until a restart). Every call gives
    /// up after the request timeout and says so; the caller records it as
    /// the application's failure reason.
    #[actix_rt::test]
    async fn r6_f11_a_github_that_never_answers_fails_the_call_with_a_timeout() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        // Accept, hold every connection open, answer nothing.
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for s in listener.incoming() {
                match s {
                    Ok(s) => held.push(s),
                    Err(_) => break,
                }
            }
        });
        let svc = GitHubPRService::with_config("tok".into(), "o".into(), "r".into(), "main".into())
            .with_api_base(format!("http://{addr}"));
        let bound = std::time::Duration::from_secs(45);
        let (applied, polled) = tokio::join!(
            tokio::time::timeout(bound, apply(&svc, "vc-elev-stall", "draft")),
            tokio::time::timeout(bound, svc.pr_state("https://github.com/o/r/pull/7")),
        );
        let applied = applied.expect("opening the pull request hung");
        let polled = polled.expect("polling the pull request hung");
        for (what, r) in [("apply", applied.map(|_| ())), ("poll", polled.map(|_| ()))] {
            let e = r.expect_err(what);
            assert!(e.contains("did not answer within"), "{what}: {e}");
        }
    }
}
