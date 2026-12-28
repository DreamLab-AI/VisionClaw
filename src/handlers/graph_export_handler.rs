use crate::adapters::sqlite_share_repository::{AccessClaim, SqliteShareRepository};
use crate::middleware::RequireAuth;
use crate::models::graph_export::*;
use crate::services::graph_serialization::GraphSerializationService;
use crate::services::share_contents::{
    as_of_today, read_pages, remove_share, remove_stored, Contents,
};
use crate::AppState;
use crate::{
    bad_request, error_json, forbidden, not_found, ok_json, too_many_requests, unauthorized,
};
use actix_web::{web, HttpRequest, HttpResponse, Result as ActixResult};
use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use uuid::Uuid;
use visionclaw_domain::models::graph::GraphData;

#[derive(Debug, Clone, Default)]
pub struct RateLimitState {
    pub requests: Vec<DateTime<Utc>>,
    pub daily_count: u32,
    pub hourly_count: u32,
}

type RateLimitStorage = Arc<RwLock<HashMap<String, RateLimitState>>>;

/// An export file waiting to be downloaded.
#[derive(Debug, Clone)]
struct ExportedFile {
    /// Pubkey of the caller who made it, the only one who may fetch it.
    owner: String,
    path: std::path::PathBuf,
    format: ExportFormat,
    compressed: bool,
    expires_at: DateTime<Utc>,
}

/// The `/api/graph-export` state. Built once in `main` and shared by every actix worker, so a
/// share and a rate-limit count are the same on every worker.
pub struct GraphExportHandler {
    serialization_service: GraphSerializationService,
    shares: Arc<SqliteShareRepository>,
    rate_limits: RateLimitStorage,
    /// Export files by the id in their download link. Kept in memory: after a
    /// restart an old link answers 404 and the caller exports again.
    exports: RwLock<HashMap<Uuid, ExportedFile>>,
    daily_export_limit: u32,
    hourly_export_limit: u32,
}

impl GraphExportHandler {
    /// A handler over `storage_path` (export and share files) and the share store.
    pub fn new(storage_path: std::path::PathBuf, shares: Arc<SqliteShareRepository>) -> Self {
        Self {
            serialization_service: GraphSerializationService::new(storage_path),
            shares,
            rate_limits: Arc::new(RwLock::new(HashMap::new())),
            exports: RwLock::new(HashMap::new()),
            daily_export_limit: 100,
            hourly_export_limit: 20,
        }
    }

    /// Write an export of `graph` that `owner`, and nobody else, may download
    /// until it expires.
    async fn export_for(
        &self,
        owner: &str,
        graph: &GraphData,
        request: &ExportRequest,
    ) -> Result<ExportResponse> {
        let (response, path) = self.serialization_service.write_export(graph, request)?;
        let file = ExportedFile {
            owner: owner.to_string(),
            path,
            format: response.format.clone(),
            compressed: response.compressed,
            expires_at: response.expires_at,
        };
        let mut exports = self.exports.write().await;
        exports.retain(|_, file| file.expires_at > Utc::now());
        exports.insert(Uuid::parse_str(&response.export_id)?, file);
        drop(exports);
        if let Err(e) = self.serialization_service.cleanup_expired_files().await {
            log::warn!("Failed to remove expired exports: {}", e);
        }
        Ok(response)
    }

    /// Count a request by `caller` (its pubkey) against the export limits. Not
    /// by address: behind the proxy every caller has the same one.
    async fn check_rate_limit(&self, caller: &str) -> Result<RateLimitInfo> {
        let mut rate_limits = self.rate_limits.write().await;
        let now = Utc::now();

        let state = rate_limits
            .entry(caller.to_string())
            .or_insert_with(RateLimitState::default);

        state
            .requests
            .retain(|&timestamp| now.signed_duration_since(timestamp).num_hours() < 24);

        let hourly_count = state
            .requests
            .iter()
            .filter(|&&timestamp| now.signed_duration_since(timestamp).num_hours() < 1)
            .count() as u32;

        let daily_count = state.requests.len() as u32;

        if daily_count >= self.daily_export_limit {
            return Ok(RateLimitInfo {
                remaining_exports: 0,
                reset_time: now + chrono::Duration::days(1),
                daily_limit: self.daily_export_limit,
                hourly_limit: self.hourly_export_limit,
            });
        }

        if hourly_count >= self.hourly_export_limit {
            return Ok(RateLimitInfo {
                remaining_exports: 0,
                reset_time: now + chrono::Duration::hours(1),
                daily_limit: self.daily_export_limit,
                hourly_limit: self.hourly_export_limit,
            });
        }

        state.requests.push(now);
        state.daily_count = daily_count + 1;
        state.hourly_count = hourly_count + 1;

        Ok(RateLimitInfo {
            remaining_exports: self.daily_export_limit - daily_count - 1,
            reset_time: now + chrono::Duration::days(1),
            daily_limit: self.daily_export_limit,
            hourly_limit: self.hourly_export_limit,
        })
    }

    /// The caller's view of the current graph (ADR-060): an export or share never carries
    /// another owner's private nodes.
    async fn get_current_graph(
        &self,
        app_state: &AppState,
        caller: &crate::settings::OptionalAuth,
    ) -> Result<GraphData> {
        use crate::actors::messages::GetGraphData;

        match app_state.graph_service_addr.send(GetGraphData).await {
            Ok(Ok(graph_data)) => {
                Ok((*crate::handlers::graph_access::caller_view(&graph_data, caller)).clone())
            }
            Ok(Err(e)) => Err(anyhow::anyhow!("Graph service error: {}", e)),
            Err(e) => Err(anyhow::anyhow!("Graph service actor not responding: {}", e)),
        }
    }
}

pub async fn export_graph(
    app_state: web::Data<AppState>,
    handler: web::Data<GraphExportHandler>,
    request: web::Json<ExportRequest>,
    caller: crate::settings::OptionalAuth,
) -> ActixResult<HttpResponse> {
    let Some(owner) = caller.0.as_ref().map(|u| u.pubkey.clone()) else {
        return unauthorized!("Exporting a graph requires a signed-in caller");
    };
    if let Some(unavailable) =
        crate::handlers::api_handler::graph::graph_unavailable(&app_state).await
    {
        return Ok(unavailable);
    }
    match handler.check_rate_limit(&owner).await {
        Ok(rate_info) if rate_info.remaining_exports == 0 => {
            return too_many_requests!("Rate limit exceeded");
        }
        Err(e) => {
            return error_json!("Rate limit check failed: {}", e);
        }
        _ => {}
    }

    let graph = match handler.get_current_graph(&app_state, &caller).await {
        Ok(graph) => graph,
        Err(e) => {
            return error_json!("Failed to get graph: {}", e);
        }
    };

    match handler.export_for(&owner, &graph, &request).await {
        Ok(export_response) => ok_json!(export_response),
        Err(e) => error_json!("Export failed: {}", e),
    }
}

/// The whole graph as it is now, for judging what a stored file may still show; the answer to
/// give instead when it cannot be read.
async fn present_graph(
    app_state: Option<&web::Data<AppState>>,
) -> std::result::Result<Arc<GraphData>, HttpResponse> {
    use crate::actors::messages::GetGraphData;

    let closed = || {
        HttpResponse::ServiceUnavailable()
            .insert_header(("Retry-After", "5"))
            .json(serde_json::json!({ "error": "The graph cannot be read now" }))
    };
    let Some(app_state) = app_state else {
        return Err(closed());
    };
    if let Some(unavailable) =
        crate::handlers::api_handler::graph::graph_unavailable(app_state).await
    {
        return Err(unavailable);
    }
    match app_state.graph_service_addr.send(GetGraphData).await {
        Ok(Ok(graph)) => Ok(graph),
        Ok(Err(e)) => {
            log::error!("Stored graph file not opened, no graph: {}", e);
            Err(closed())
        }
        Err(e) => {
            log::error!("Stored graph file not opened, no graph: {}", e);
            Err(closed())
        }
    }
}

/// `GET /api/graph/download/{id}`: the file behind an export's `download_url`,
/// for the caller who made it. An unknown, expired or someone else's export
/// all answer the same 404, so the reply does not say which ids exist. Pages the
/// caller can no longer see are left out, as from a share.
pub async fn download_export(
    app_state: Option<web::Data<AppState>>,
    handler: web::Data<GraphExportHandler>,
    id: web::Path<String>,
    caller: crate::settings::auth_extractor::AuthenticatedUser,
) -> ActixResult<HttpResponse> {
    download_for(
        &handler,
        &id,
        &caller.pubkey,
        present_graph(app_state.as_ref()),
    )
    .await
}

async fn download_for(
    handler: &GraphExportHandler,
    id: &str,
    caller: &str,
    graph: impl std::future::Future<Output = std::result::Result<Arc<GraphData>, HttpResponse>>,
) -> ActixResult<HttpResponse> {
    // The id only selects a record; the path is the one the server wrote to.
    let file = match Uuid::parse_str(id) {
        Ok(id) => handler.exports.read().await.get(&id).cloned(),
        Err(_) => None,
    };
    let Some(file) = file.filter(|f| f.owner == caller && f.expires_at > Utc::now()) else {
        return not_found!("Export not found");
    };
    let graph = match graph.await {
        Ok(graph) => graph,
        Err(unavailable) => return Ok(unavailable),
    };
    let bytes = match tokio::fs::read(&file.path).await {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return not_found!("Export not found")
        }
        Err(e) => return error_json!("Failed to read export file: {}", e),
    };
    let contents = match read_as_of_today(
        bytes,
        file.path.clone(),
        file.compressed,
        file.format.clone(),
        graph,
        Some(caller.to_string()),
    )
    .await
    {
        Ok(contents) => contents,
        // The error may quote the file, so it goes to the log only.
        Err(e) => {
            log::error!("A stored export file could not be read: {}", e);
            return error_json!("Failed to read export file");
        }
    };
    let mut response = stored_file_answer(&file.format, file.compressed, &contents, true);
    response.insert_header((
        "Content-Disposition",
        format!("attachment; filename=\"graph.{}\"", file.format),
    ));
    Ok(response.body(contents.bytes))
}

/// [`as_of_today`] off the async workers: a large file takes a while to read. `path` is where
/// `bytes` came from; the record of its pages lies beside it.
async fn read_as_of_today(
    bytes: Vec<u8>,
    path: std::path::PathBuf,
    compressed: bool,
    format: ExportFormat,
    graph: Arc<GraphData>,
    maker: Option<String>,
) -> Result<Contents> {
    let filter_on = visionclaw_domain::utils::visibility_filter::filter_enabled();
    tokio::task::spawn_blocking(move || {
        as_of_today(
            bytes,
            read_pages(&path)?.as_ref(),
            compressed,
            &format,
            &graph,
            maker.as_deref(),
            filter_on,
        )
    })
    .await?
}

/// The headers of a stored graph file. Only its maker is told how many pages were left out. It is
/// no secret from others: gaps in the node numbers show that nodes are missing, as in every partial
/// view of the graph.
fn stored_file_answer(
    format: &ExportFormat,
    compressed: bool,
    contents: &Contents,
    to_maker: bool,
) -> actix_web::HttpResponseBuilder {
    let mut response = HttpResponse::Ok();
    response
        .content_type(content_type(format))
        // The next answer may hold less.
        .insert_header(("Cache-Control", "private, no-store"));
    if compressed {
        response.insert_header(("Content-Encoding", "gzip"));
    }
    if to_maker && contents.left_out > 0 {
        response.insert_header(("X-Nodes-Left-Out", contents.left_out.to_string()));
    }
    response
}

fn content_type(format: &ExportFormat) -> &'static str {
    match format {
        ExportFormat::Json => "application/json",
        ExportFormat::Gexf | ExportFormat::Graphml => "application/xml",
        ExportFormat::Csv => "text/csv",
        ExportFormat::Dot => "text/plain",
    }
}

pub async fn share_graph(
    request: web::Json<ShareRequest>,
    app_state: web::Data<AppState>,
    handler: web::Data<GraphExportHandler>,
    caller: crate::settings::OptionalAuth,
) -> ActixResult<HttpResponse> {
    // Every share has a creator, so someone can always delete it (VC-19); an anonymous caller
    // cannot create one.
    let Some(creator) = caller.0.as_ref().map(|u| u.pubkey.clone()) else {
        return unauthorized!("Sharing a graph requires a signed-in caller");
    };
    if let Some(unavailable) =
        crate::handlers::api_handler::graph::graph_unavailable(&app_state).await
    {
        return Ok(unavailable);
    }
    match handler.check_rate_limit(&creator).await {
        Ok(rate_info) if rate_info.remaining_exports == 0 => {
            return too_many_requests!("Rate limit exceeded");
        }
        Err(e) => {
            return error_json!("Rate limit check failed: {}", e);
        }
        _ => {}
    }

    let graph = match handler.get_current_graph(&app_state, &caller).await {
        Ok(graph) => graph,
        Err(e) => {
            return error_json!("Failed to get graph: {}", e);
        }
    };

    match handler
        .serialization_service
        .create_shared_graph(&graph, &request, Some(creator))
        .await
    {
        Ok((shared_graph, share_response)) => match handler.shares.insert(&shared_graph).await {
            Ok(()) => ok_json!(share_response),
            Err(e) => {
                if let Err(rm) = remove_stored(shared_graph.file_path.as_ref()) {
                    log::warn!("Failed to remove unrecorded share file: {}", rm);
                }
                error_json!("Failed to record shared graph: {}", e)
            }
        },
        Err(e) => error_json!("Failed to create shared graph: {}", e),
    }
}

/// `GET /api/graph-export/shared/{id}`: the stored file, without the pages that are gone or that
/// the share's maker could no longer see today.
pub async fn get_shared_graph(
    app_state: Option<web::Data<AppState>>,
    handler: web::Data<GraphExportHandler>,
    path: web::Path<String>,
    query: web::Query<HashMap<String, String>>,
    caller: crate::settings::OptionalAuth,
) -> ActixResult<HttpResponse> {
    open_share(
        &handler,
        &path,
        &query,
        crate::handlers::graph_access::caller_pubkey(&caller),
        present_graph(app_state.as_ref()),
    )
    .await
}

async fn open_share(
    handler: &GraphExportHandler,
    id: &str,
    query: &HashMap<String, String>,
    caller: Option<&str>,
    graph: impl std::future::Future<Output = std::result::Result<Arc<GraphData>, HttpResponse>>,
) -> ActixResult<HttpResponse> {
    let share_id = match Uuid::parse_str(id) {
        Ok(id) => id,
        Err(_) => {
            return bad_request!("Invalid share ID format");
        }
    };

    let shared_graph = match handler.shares.get(share_id).await {
        Ok(Some(graph)) => graph,
        Ok(None) => return not_found!("Shared graph not found"),
        Err(e) => return error_json!("Failed to read share store: {}", e),
    };

    if shared_graph.is_expired() {
        return Ok(HttpResponse::Gone().json(serde_json::json!({
            "error": "Shared graph has expired"
        })));
    }

    if shared_graph.access_limit_reached() {
        return forbidden!("Access limit reached for this shared graph");
    }

    if let Some(password) = query.get("password") {
        if !shared_graph.validate_password(password) {
            return unauthorized!("Invalid password");
        }
    } else if shared_graph.password_hash.is_some() {
        return unauthorized!("Password required");
    }

    let graph = match graph.await {
        Ok(graph) => graph,
        Err(unavailable) => return Ok(unavailable),
    };
    let bytes = match tokio::fs::read(&shared_graph.file_path).await {
        Ok(bytes) => bytes,
        Err(e) => return error_json!("Failed to read shared graph file: {}", e),
    };
    let maker = shared_graph.creator_id.clone();
    let to_maker = maker.is_some() && maker.as_deref() == caller;
    let contents = match read_as_of_today(
        bytes,
        shared_graph.file_path.clone().into(),
        shared_graph.compressed,
        shared_graph.original_format.clone(),
        graph,
        maker,
    )
    .await
    {
        Ok(contents) => contents,
        // The error may quote the file, so it goes to the log only.
        Err(e) => {
            log::error!("A stored shared graph file could not be read: {}", e);
            return error_json!("Failed to read shared graph file");
        }
    };

    // Counted only now: an answer that could not be given uses up no access.
    match handler.shares.claim_access(share_id).await {
        Ok(AccessClaim::Granted) => {}
        Ok(AccessClaim::LimitReached) => {
            return forbidden!("Access limit reached for this shared graph")
        }
        Ok(AccessClaim::NotFound) => return not_found!("Shared graph not found"),
        Err(e) => return error_json!("Failed to read share store: {}", e),
    }

    let mut response = stored_file_answer(
        &shared_graph.original_format,
        shared_graph.compressed,
        &contents,
        to_maker,
    );
    Ok(response.body(contents.bytes))
}

pub async fn publish_graph(
    _app_state: web::Data<AppState>,
    _request: web::Json<PublishRequest>,
    _req: HttpRequest,
) -> ActixResult<HttpResponse> {
    Ok(HttpResponse::NotImplemented().json(serde_json::json!({
        "error": "Graph publishing not yet implemented"
    })))
}

pub async fn delete_shared_graph(
    handler: web::Data<GraphExportHandler>,
    path: web::Path<String>,
    caller: crate::settings::OptionalAuth,
) -> ActixResult<HttpResponse> {
    let share_id = match Uuid::parse_str(&path.into_inner()) {
        Ok(id) => id,
        Err(_) => {
            return bad_request!("Invalid share ID format");
        }
    };

    // Only the recorded creator may delete, plus a power user for a legacy creator-less share;
    // anyone else and an anonymous caller get "not found", so the refusal does not confirm the
    // share exists (review L1). The rules are the store's `withdraw_owned` and `withdraw_unowned`, which also stop
    // the share being served before anything is removed.
    let is_power_user = caller.0.as_ref().is_some_and(|u| u.is_power_user);
    let caller = caller.0.as_ref().map(|u| u.pubkey.as_str());
    let withdrawn = match handler.shares.withdraw_owned(share_id, caller).await {
        Ok(Some(share)) => Some(share),
        // A legacy share with no recorded creator (made before creators were required) may be
        // deleted by a power user, so it is not undeletable forever. Any other refusal still
        // reads as "not found".
        Ok(None) if is_power_user => match handler.shares.withdraw_unowned(share_id).await {
            Ok(share) => share,
            Err(e) => return error_json!("Failed to update share store: {}", e),
        },
        Ok(None) => None,
        Err(e) => return error_json!("Failed to update share store: {}", e),
    };

    match withdrawn {
        Some(share) => {
            if let Err(e) = remove_share(&handler.shares, &share).await {
                log::warn!("A withdrawn share keeps its record, {e}");
                return Ok(HttpResponse::InternalServerError().json(serde_json::json!({
                    "error": "The share was not deleted. It is no longer served; delete it again \
                              to retry."
                })));
            }

            ok_json!(serde_json::json!({
                "message": "Shared graph deleted successfully",
                "deleted_id": share_id
            }))
        }
        None => not_found!("Shared graph not found"),
    }
}

pub async fn get_export_stats() -> ActixResult<HttpResponse> {
    Ok(HttpResponse::NotImplemented().json(serde_json::json!({
        "error": "Export statistics not yet implemented"
    })))
}

/// Mount `GET /graph/download/{id}`, the link an export returns. Register it
/// before the `/graph` scope: a scope that matches the prefix does not fall
/// through to a later route.
pub fn configure_download(cfg: &mut web::ServiceConfig, handler: web::Data<GraphExportHandler>) {
    cfg.service(
        web::resource("/graph/download/{id}")
            .app_data(handler)
            .wrap(RequireAuth::authenticated())
            .route(web::get().to(download_export)),
    );
}

/// Mount `/graph-export`. `handler` is built once, before `HttpServer::new`, and cloned into
/// every worker: a handler built here would be per worker (the share-loss bug).
pub fn configure_routes(cfg: &mut web::ServiceConfig, handler: web::Data<GraphExportHandler>) {
    // Note: Using /graph-export to avoid conflict with /graph scope from api_handler/graph/mod.rs
    // Routes become /api/graph-export/*
    cfg.service(
        web::scope("/graph-export")
            .app_data(handler)
            .wrap(RequireAuth::authenticated())
            .route("", web::post().to(export_graph))
            .service(
                web::resource("/share")
                    // The body may hold the share's password.
                    .app_data(crate::handlers::nostr_handler::secret_json())
                    .route(web::post().to(share_graph)),
            )
            .route("/shared/{id}", web::get().to(get_shared_graph))
            .route("/shared/{id}", web::delete().to(delete_shared_graph))
            .route("/publish", web::post().to(publish_graph))
            .route("/stats", web::get().to(get_export_stats)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::SqliteShareRepository;
    use actix_web::body::MessageBody;
    use visionclaw_domain::models::graph_export::{NewSharedGraph, SharedGraph};

    async fn store(dir: &std::path::Path) -> Arc<SqliteShareRepository> {
        Arc::new(
            SqliteShareRepository::open(&dir.join("shares.sqlite3"))
                .await
                .unwrap(),
        )
    }

    #[actix_rt::test]
    async fn test_rate_limiting() -> Result<()> {
        let temp_dir = tempfile::tempdir()?;
        let handler =
            GraphExportHandler::new(temp_dir.path().to_path_buf(), store(temp_dir.path()).await);

        let rate_info = handler.check_rate_limit("caller-a").await?;
        assert!(rate_info.remaining_exports > 0);

        let rate_info2 = handler.check_rate_limit("caller-a").await?;
        assert!(rate_info2.remaining_exports < rate_info.remaining_exports);

        // One caller's limit is not another's.
        while handler
            .check_rate_limit("caller-a")
            .await?
            .remaining_exports
            > 0
        {}
        assert!(
            handler
                .check_rate_limit("caller-b")
                .await?
                .remaining_exports
                > 0
        );

        Ok(())
    }

    fn share_of(file: &std::path::Path) -> SharedGraph {
        SharedGraph::new(NewSharedGraph {
            title: "t".into(),
            description: None,
            creator_id: Some("a".into()),
            file_path: file.to_string_lossy().into_owned(),
            file_size: 2,
            compressed: false,
            original_format: ExportFormat::Json,
            node_count: 0,
            edge_count: 0,
        })
    }

    async fn fetch(handler: &web::Data<GraphExportHandler>, id: Uuid) -> HttpResponse {
        let graph = async { Ok(Arc::new(GraphData::new())) };
        open_share(handler, &id.to_string(), &HashMap::new(), None, graph)
            .await
            .unwrap()
    }

    #[actix_rt::test]
    async fn a_share_made_on_one_worker_is_found_on_another_and_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.json");
        std::fs::write(&file, b"{}").unwrap();
        let share = share_of(&file);
        let id = share.id;

        // `main` builds one handler and every worker clones the same `web::Data`.
        let built_once = web::Data::new(GraphExportHandler::new(
            dir.path().to_path_buf(),
            store(dir.path()).await,
        ));
        let worker_a = built_once.clone();
        let worker_b = built_once.clone();
        worker_a.shares.insert(&share).await.unwrap();
        let resp = fetch(&worker_b, id).await;
        assert_eq!(resp.status(), actix_web::http::StatusCode::OK);
        assert_eq!(resp.into_body().try_into_bytes().unwrap().as_ref(), b"{}");
        drop((built_once, worker_a, worker_b));

        // A restart opens the same store file.
        let restarted = web::Data::new(GraphExportHandler::new(
            dir.path().to_path_buf(),
            store(dir.path()).await,
        ));
        assert_eq!(
            fetch(&restarted, id).await.status(),
            actix_web::http::StatusCode::OK
        );
        assert_eq!(
            restarted
                .shares
                .get(id)
                .await
                .unwrap()
                .unwrap()
                .access_count,
            2,
            "both reads were counted in the one store"
        );
    }

    #[actix_rt::test]
    async fn a_share_past_its_access_limit_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.json");
        std::fs::write(&file, b"{}").unwrap();
        let mut share = share_of(&file);
        share.max_access_count = Some(1);
        let handler = web::Data::new(GraphExportHandler::new(
            dir.path().to_path_buf(),
            store(dir.path()).await,
        ));
        handler.shares.insert(&share).await.unwrap();
        assert_eq!(fetch(&handler, share.id).await.status(), 200);
        assert_eq!(fetch(&handler, share.id).await.status(), 403);
        assert_eq!(fetch(&handler, Uuid::new_v4()).await.status(), 404);
    }

    /// The maker's file of the pages Stays and Gone, opened when only Stays is left.
    #[actix_rt::test]
    async fn a_share_is_opened_without_the_pages_that_are_gone() {
        let page = |name: &str| {
            let mut node = visionclaw_domain::models::node::Node::new(name.into());
            let file = format!("{name}.md");
            node.metadata = HashMap::from([
                ("source_file".to_string(), file),
                ("public".to_string(), "true".to_string()),
            ]);
            node
        };
        let mut made = GraphData::new();
        made.nodes = vec![page("Stays"), page("Gone")];
        let dir = tempfile::tempdir().unwrap();
        let handler = GraphExportHandler::new(dir.path().to_path_buf(), store(dir.path()).await);
        let request = ShareRequest {
            max_access_count: Some(2),
            ..Default::default()
        };
        let (share, _) = handler
            .serialization_service
            .create_shared_graph(&made, &request, Some("maker".into()))
            .await
            .unwrap();
        handler.shares.insert(&share).await.unwrap();
        let on_disk = std::fs::read(&share.file_path).unwrap();
        let id = share.id.to_string();
        let query = HashMap::new();

        // No graph, no share, and no access used up.
        let none = async { Err(HttpResponse::ServiceUnavailable().finish()) };
        let closed = open_share(&handler, &id, &query, Some("maker"), none).await;
        assert_eq!(closed.unwrap().status(), 503);
        let unmounted = present_graph(None).await.unwrap_err();
        assert_eq!(unmounted.status(), 503);
        let stored = handler.shares.get(share.id).await.unwrap().unwrap();
        assert_eq!(stored.access_count, 0);

        for (caller, told) in [("maker", Some("1")), ("reader", None)] {
            let mut left = GraphData::new();
            left.nodes = vec![page("Stays")];
            let present = async { Ok(Arc::new(left)) };
            let answer = open_share(&handler, &id, &query, Some(caller), present)
                .await
                .unwrap();
            assert_eq!(answer.status(), 200);
            let header = |name: &str| {
                let value = answer.headers().get(name);
                value.map(|v| v.to_str().unwrap().to_string())
            };
            assert_eq!(header("x-nodes-left-out").as_deref(), told, "{caller}");
            assert_eq!(header("content-encoding").as_deref(), Some("gzip"));
            let body = answer.into_body().try_into_bytes().unwrap();
            let mut text = String::new();
            let mut decoder = flate2::read::GzDecoder::new(body.as_ref());
            std::io::Read::read_to_string(&mut decoder, &mut text).unwrap();
            assert!(text.contains("Stays") && !text.contains("Gone"), "{text}");
        }
        assert_eq!(
            std::fs::read(&share.file_path).unwrap(),
            on_disk,
            "the stored file is not rewritten"
        );
    }

    /// The record of a GEXF share is used when it is opened, and goes with it.
    #[actix_rt::test]
    async fn the_record_of_a_share_lies_beside_it_until_it_is_deleted() {
        use crate::services::share_contents::pages_path;
        use crate::settings::auth_extractor::{AuthenticatedUser, OptionalAuth};

        let mut page = visionclaw_domain::models::node::Node::new("Page".into());
        page.label = "Old title".into();
        page.metadata = HashMap::from([
            ("source_file".to_string(), "Page.md".to_string()),
            ("public".to_string(), "true".to_string()),
        ]);
        let mut graph = GraphData::new();
        graph.nodes.push(page);
        let dir = tempfile::tempdir().unwrap();
        let handler = web::Data::new(GraphExportHandler::new(
            dir.path().to_path_buf(),
            store(dir.path()).await,
        ));
        let request = ShareRequest {
            export_format: ExportFormat::Gexf,
            ..Default::default()
        };
        let (share, _) = handler
            .serialization_service
            .create_shared_graph(&graph, &request, Some("maker".into()))
            .await
            .unwrap();
        handler.shares.insert(&share).await.unwrap();
        let file = std::path::PathBuf::from(&share.file_path);
        assert!(pages_path(&file).exists());

        // Only the record can tell that the page is still there under another title.
        graph.nodes[0].label = "New title".into();
        let id = share.id.to_string();
        let present = async { Ok(Arc::new(graph)) };
        let answer = open_share(&handler, &id, &HashMap::new(), None, present)
            .await
            .unwrap();
        let body = answer.into_body().try_into_bytes().unwrap();
        assert_eq!(body, std::fs::read(&file).unwrap());

        let maker = OptionalAuth(Some(AuthenticatedUser {
            pubkey: "maker".into(),
            is_power_user: false,
        }));
        let deleted = delete_shared_graph(handler.clone(), id.into(), maker).await;
        assert_eq!(deleted.unwrap().status(), 200);
        assert!(!file.exists() && !pages_path(&file).exists());
    }

    /// Deleting removes the file first: what cannot be removed keeps its record, is served to
    /// nobody, and can be deleted again.
    #[actix_rt::test]
    async fn a_delete_that_cannot_remove_the_file_says_so_and_stops_serving_it() {
        use crate::adapters::sqlite_share_repository::AccessClaim;
        use crate::settings::auth_extractor::{AuthenticatedUser, OptionalAuth};
        let by = |pubkey: &str| {
            OptionalAuth(Some(AuthenticatedUser {
                pubkey: pubkey.into(),
                is_power_user: false,
            }))
        };
        let dir = tempfile::tempdir().unwrap();
        let handler = web::Data::new(GraphExportHandler::new(
            dir.path().to_path_buf(),
            store(dir.path()).await,
        ));
        // A folder that holds something cannot be unlinked as a file.
        let file = dir.path().join("stuck.json");
        std::fs::create_dir_all(file.join("inside")).unwrap();
        let share = share_of(&file);
        let (id, path) = (share.id, || share.id.to_string().into());
        handler.shares.insert(&share).await.unwrap();

        let other = delete_shared_graph(handler.clone(), path(), by("b")).await;
        assert_eq!(other.unwrap().status(), 404);
        assert!(!handler.shares.get(id).await.unwrap().unwrap().is_expired());

        let refused = delete_shared_graph(handler.clone(), path(), by("a"))
            .await
            .unwrap();
        assert_eq!(refused.status(), 500);
        let said = refused.into_body().try_into_bytes().unwrap();
        let said = String::from_utf8(said.to_vec()).unwrap();
        assert!(said.contains("was not deleted"), "{said}");
        assert!(!said.contains("stuck.json"), "{said}");
        assert!(handler.shares.get(id).await.unwrap().is_some(), "kept");
        assert_eq!(fetch(&handler, id).await.status(), 410);
        // Nor to a read that had got past the checks before the delete.
        assert!(handler.shares.claim_access(id).await.unwrap() != AccessClaim::Granted);

        // Once the file can go, so does the record; a file already gone is no obstacle.
        std::fs::remove_dir_all(&file).unwrap();
        let done = delete_shared_graph(handler.clone(), path(), by("a")).await;
        assert_eq!(done.unwrap().status(), 200);
        assert!(handler.shares.get(id).await.unwrap().is_none());
    }

    /// A share request that is refused for its shape does not get its password back.
    #[actix_web::test]
    async fn a_malformed_share_request_does_not_echo_its_password() {
        use crate::services::nostr_service::NostrService;
        use crate::utils::nip98::{build_auth_header, generate_nip98_token, Nip98Config};
        use actix_web::{test, App};

        let dir = tempfile::tempdir().unwrap();
        let handler = web::Data::new(GraphExportHandler::new(
            dir.path().to_path_buf(),
            store(dir.path()).await,
        ));
        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(NostrService::new()))
                .service(web::scope("/api").configure(|cfg| configure_routes(cfg, handler))),
        )
        .await;
        let uri = "/api/graph-export/share";
        let body = r#"{"title":"t","password":77815599}"#;
        let probe = test::TestRequest::post().uri(uri).to_http_request();
        let signed = Nip98Config {
            url: crate::utils::auth::nip98_request_url(&probe),
            method: "POST".into(),
            body: Some(body.into()),
        };
        let token = generate_nip98_token(&nostr_sdk::prelude::Keys::generate(), &signed).unwrap();
        let r = test::TestRequest::post()
            .uri(uri)
            .insert_header(("Authorization", build_auth_header(&token)))
            .insert_header(("content-type", "application/json"))
            .set_payload(body);
        let r = test::call_service(&app, r.to_request()).await;
        assert_eq!(r.status(), 400);
        let said = String::from_utf8(test::read_body(r).await.to_vec()).unwrap();
        assert!(!said.contains("7781"), "{said}");
        assert!(said.contains("not a valid request"), "{said}");
    }

    /// The link an export returns is a route that serves the file: to the
    /// caller who made it, until it expires, and to nobody else.
    #[actix_web::test]
    async fn an_export_is_downloaded_by_its_maker_alone_until_it_expires() {
        use crate::services::nostr_service::NostrService;
        use crate::utils::nip98::{build_auth_header, generate_nip98_token, Nip98Config};
        use actix_web::{test, App};
        use nostr_sdk::prelude::Keys;

        let dir = tempfile::tempdir().unwrap();
        let handler = web::Data::new(GraphExportHandler::new(
            dir.path().to_path_buf(),
            store(dir.path()).await,
        ));
        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(NostrService::new()))
                .service(
                    web::scope("/api")
                        .configure(|cfg| configure_download(cfg, handler.clone()))
                        .configure(crate::handlers::api_handler::graph::config),
                ),
        )
        .await;
        let (maker, other) = (Keys::generate(), Keys::generate());
        let get = |path: &str, keys: Option<&Keys>| {
            // A signature is single-use, so each request has its own URI.
            let uri = format!("{path}?n={}", Uuid::new_v4());
            let mut req = test::TestRequest::get().uri(&uri);
            if let Some(keys) = keys {
                let probe = test::TestRequest::default().uri(&uri).to_http_request();
                let config = Nip98Config {
                    url: crate::utils::auth::nip98_request_url(&probe),
                    method: "GET".into(),
                    body: None,
                };
                let token = generate_nip98_token(keys, &config).unwrap();
                req = req.insert_header(("Authorization", build_auth_header(&token)));
            }
            test::call_service(&app, req.to_request())
        };

        let mut graph = GraphData::new();
        let mut node = visionclaw_domain::models::node::Node::new("a".into());
        node.id = 7;
        node.metadata.insert("public".into(), "true".into());
        graph.nodes.push(node);
        let owner = maker.public_key().to_hex();
        for (compress, format) in [(false, ExportFormat::Graphml), (true, ExportFormat::Json)] {
            let request = ExportRequest {
                format,
                compress,
                ..Default::default()
            };
            let export = handler.export_for(&owner, &graph, &request).await.unwrap();
            let id = Uuid::parse_str(&export.export_id).unwrap();
            let on_disk = std::fs::read(&handler.exports.read().await[&id].path).unwrap();
            let link = export.download_url.as_str();

            // The route has no graph here, so it gives the file to nobody.
            assert_eq!(get(link, Some(&maker)).await.status(), 503);
            let present = async { Ok(Arc::new(graph.clone())) };
            let res = download_for(&handler, &export.export_id, &owner, present)
                .await
                .unwrap();
            assert_eq!(res.status(), 200);
            let headers = res.headers().clone();
            assert_eq!(
                *headers.get("content-disposition").unwrap(),
                format!("attachment; filename=\"graph.{}\"", request.format)
            );
            assert_eq!(headers.contains_key("content-encoding"), compress);
            let body = res.into_body().try_into_bytes().unwrap();
            assert_eq!(body, on_disk);
            assert_eq!(body.len() as u64, export.file_size);

            assert_eq!(get(link, None).await.status(), 401);
            assert_eq!(get(link, Some(&other)).await.status(), 404);

            handler
                .exports
                .write()
                .await
                .get_mut(&id)
                .unwrap()
                .expires_at = Utc::now();
            assert_eq!(get(link, Some(&maker)).await.status(), 404, "expired");
        }
        for unknown in [Uuid::new_v4().to_string(), "..%2Fshares.sqlite3".into()] {
            let link = format!("/api/graph/download/{unknown}");
            assert_eq!(get(&link, Some(&maker)).await.status(), 404, "{unknown}");
        }
        // The `/graph` scope behind it still answers (500: no state here).
        assert_ne!(get("/api/graph/settlement", None).await.status(), 404);
    }
}
