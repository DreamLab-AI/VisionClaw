use crate::actors::messages::{
    AddNodesFromMetadata, GetNodeData as GetGpuNodeData, GetSettings, UpdateMetadata,
};
use crate::{error_json, ok_json};
use actix_web::{web, Error as ActixError, HttpResponse, Responder, Result};
use log::{debug, error, info};
use serde_json::json;
use std::sync::Arc;

use crate::services::file_service::{FileService, MARKDOWN_DIR};
use crate::AppState;

pub async fn fetch_and_process_files(state: web::Data<AppState>) -> Result<impl Responder> {
    info!("Initiating optimized file fetch and processing");

    let mut metadata_store = match FileService::load_or_create_metadata() {
        Ok(store) => store,
        Err(e) => {
            error!("Failed to load or create metadata: {}", e);
            return Ok(HttpResponse::InternalServerError().json(json!({
                "status": "error",
                "message": format!("Failed to initialize metadata: {}", e)
            })));
        }
    };

    let settings = match state.settings_addr.send(GetSettings).await {
        Ok(Ok(s)) => Arc::new(tokio::sync::RwLock::new(s)),
        _ => {
            error!("Failed to retrieve settings from OptimizedSettingsActor");
            return Ok(HttpResponse::InternalServerError().json(json!({
                "status": "error",
                "message": "Failed to retrieve application settings"
            })));
        }
    };

    let file_service = FileService::new(settings.clone());

    match file_service
        .fetch_and_process_files(
            state.content_api.clone(),
            settings.clone(),
            &mut metadata_store,
        )
        .await
    {
        Ok(processed_files) => {
            let file_names: Vec<String> = processed_files
                .iter()
                .map(|pf| pf.file_name.clone())
                .collect();

            info!(
                "Successfully processed {} public markdown files",
                processed_files.len()
            );

            {
                if let Err(e) = state
                    .metadata_addr
                    .send(UpdateMetadata {
                        metadata: metadata_store.clone(),
                    })
                    .await
                {
                    error!(
                        "Failed to send UpdateMetadata message to MetadataActor: {}",
                        e
                    );
                }
            }

            if let Err(e) = FileService::save_metadata(&metadata_store) {
                error!("Failed to save metadata: {}", e);
                return Ok(HttpResponse::InternalServerError().json(json!({
                    "status": "error",
                    "message": format!("Failed to save metadata: {}", e)
                })));
            }

            match state
                .graph_service_addr
                .send(AddNodesFromMetadata {
                    metadata: metadata_store.clone(),
                })
                .await
            {
                Ok(Ok(())) => {
                    info!("Graph data structure updated successfully via GraphServiceActor");

                    #[cfg(feature = "gpu")]
                    if let Some(gpu_addr) = state.get_gpu_compute_addr().await {
                        match gpu_addr.send(GetGpuNodeData).await {
                            Ok(Ok(_nodes)) => {
                                debug!("GPU node data fetched successfully after graph update");
                            }
                            Ok(Err(e)) => {
                                error!("Failed to get node data from GPU actor: {}", e);
                            }
                            Err(e) => {
                                error!("Mailbox error getting node data from GPU actor: {}", e);
                            }
                        }
                    }

                    ok_json!(json!({
                        "status": "success",
                        "processed_files": file_names
                    }))
                }
                Ok(Err(e)) => {
                    error!(
                        "GraphServiceActor failed to build graph from metadata: {}",
                        e
                    );
                    error_json!(json!({
                        "status": "error",
                        "message": format!("Failed to build graph: {}", e)
                    }))
                }
                Err(e) => {
                    error!("Failed to build graph data: {}", e);
                    error_json!(json!({
                        "status": "error",
                        "message": format!("Failed to build graph data: {}", e)
                    }))
                }
            }
        }
        Err(e) => {
            error!("Error processing files: {}", e);
            Ok(HttpResponse::InternalServerError().json(json!({
                "status": "error",
                "message": format!("Error processing files: {}", e)
            })))
        }
    }
}

pub async fn get_file_content(
    _state: web::Data<AppState>,
    file_name: web::Path<String>,
    caller: crate::settings::OptionalAuth,
) -> HttpResponse {
    serve_file_content(
        std::path::Path::new(MARKDOWN_DIR),
        &file_name,
        caller.0.as_ref().map(|u| u.pubkey.as_str()),
        visionclaw_domain::utils::visibility_filter::filter_enabled(),
    )
}

/// The one "no such file" reply. A page the caller may not see gets exactly this too, so a
/// hidden name and an unknown one are indistinguishable (ADR-060).
fn file_not_found(file_name: &str) -> HttpResponse {
    HttpResponse::NotFound().json(json!({
        "status": "error",
        "message": format!("File not found or unreadable: {}", file_name)
    }))
}

/// Serve `file_name` from `base_dir`, refusing traversal. With the visibility filter on, only a
/// markdown page whose frontmatter says `public: true` is served, judged by the same
/// `vault_core` reading the sync uses to mark a node public (`page_parser.rs`), then put
/// through the node policy (`node_is_visible`). Anything else, including a page that does not
/// parse, answers as missing (fail closed).
pub(crate) fn serve_file_content(
    base_dir: &std::path::Path,
    file_name: &str,
    caller: Option<&str>,
    filter_on: bool,
) -> HttpResponse {
    // SECURITY: Reject path traversal attempts
    if file_name.contains("..") || file_name.starts_with('/') || file_name.contains('\0') {
        error!(
            "Path traversal attempt blocked for file_name: {}",
            file_name
        );
        return HttpResponse::BadRequest().json(json!({
            "status": "error",
            "message": "Invalid file name"
        }));
    }

    let base = match base_dir.canonicalize() {
        Ok(p) => p,
        Err(e) => {
            error!("Failed to canonicalize MARKDOWN_DIR: {}", e);
            return HttpResponse::InternalServerError().json(json!({
                "status": "error",
                "message": "Server configuration error"
            }));
        }
    };

    // A missing page and a hidden one take the same steps (VC-19 residual): resolve, read, then
    // the visibility decision runs on whatever was read (nothing, for a missing page), and only
    // then is the outcome chosen. A missing page used to answer before any read or parse, a
    // measurably faster "no" than a hidden page's.
    let content = match base_dir.join(file_name).canonicalize() {
        Ok(canonical_path) => {
            // SECURITY: Verify the resolved path is within MARKDOWN_DIR
            if !canonical_path.starts_with(&base) {
                error!(
                    "Path traversal attempt blocked: resolved path escapes MARKDOWN_DIR for file_name: {}",
                    file_name
                );
                return HttpResponse::BadRequest().json(json!({
                    "status": "error",
                    "message": "Invalid file name"
                }));
            }
            std::fs::read_to_string(&canonical_path)
                .map_err(|e| error!("Failed to read file {}: {}", file_name, e))
                .ok()
        }
        Err(e) => {
            error!("Failed to read file {}: {}", file_name, e);
            None
        }
    };
    let visible =
        !filter_on || page_is_visible(file_name, content.as_deref().unwrap_or(""), caller);
    match content {
        Some(content) if visible => HttpResponse::Ok().body(content),
        _ => file_not_found(file_name),
    }
}

/// Whether the caller may read this page: project it to the node a sync would build (public iff
/// `vault_core` reads `public: true`; no producer sets an owner) and ask the node policy.
fn page_is_visible(file_name: &str, content: &str, caller: Option<&str>) -> bool {
    if !file_name.ends_with(".md") {
        return false;
    }
    let Ok(page) = vault_core::page::parse_page("", file_name, content) else {
        return false;
    };
    let mut node = visionclaw_domain::models::node::Node::default();
    // The flat markdown mirror has no vault layout and no vocabulary: the same
    // `public: true` reading as `FileService`'s gate. `visibility` cannot
    // publish here but vetoes, and `Page::is_public` holds back a page whose
    // `file_name` may not be published (`misc`, `journals`, a dot-folder).
    // What the flat name no longer shows, the page's own folder and vault, was
    // judged when the page was mirrored (`FileService::mirror_admits`).
    if page.is_public(vault_core::visibility::Rules::PublicFlag) {
        node.metadata
            .insert("public".to_string(), "true".to_string());
    }
    visionclaw_domain::utils::visibility_filter::node_is_visible(&node, caller)
}

pub async fn refresh_graph(
    state: web::Data<AppState>,
    caller: crate::settings::OptionalAuth,
) -> Result<impl Responder> {
    info!("Manually triggering graph refresh - returning current state");

    match state
        .graph_service_addr
        .send(crate::actors::messages::GetGraphData)
        .await
    {
        Ok(Ok(graph_data)) => {
            // ADR-060: the caller's view's counts, so hidden nodes are not counted.
            let counts = crate::handlers::graph_access::visible_counts(
                &graph_data,
                crate::handlers::graph_access::caller_pubkey(&caller),
                visionclaw_domain::utils::visibility_filter::filter_enabled(),
            );
            debug!(
                "Retrieved current graph state with {} nodes and {} edges (caller view)",
                counts.nodes, counts.edges
            );

            ok_json!(json!({
                "status": "success",
                "message": "Graph data retrieved successfully",
                "nodes_count": counts.nodes,
                "edges_count": counts.edges
            }))
        }
        Ok(Err(e)) => {
            error!("Failed to get current graph data: {}", e);
            error_json!(json!({
                "status": "error",
                "message": format!("Failed to retrieve current graph data: {}", e)
            }))
        }
        Err(e) => {
            error!("Mailbox error getting graph data: {}", e);
            error_json!(json!({
                "status": "error",
                "message": "Graph service unavailable"
            }))
        }
    }
}

pub async fn update_graph(state: web::Data<AppState>) -> Result<HttpResponse, ActixError> {
    let metadata_store = match FileService::load_or_create_metadata() {
        Ok(store) => store,
        Err(e) => {
            error!("Failed to load metadata: {}", e);
            return Ok(HttpResponse::InternalServerError().json(json!({
                "status": "error",
                "message": format!("Failed to load metadata: {}", e)
            })));
        }
    };

    match state
        .graph_service_addr
        .send(AddNodesFromMetadata {
            metadata: metadata_store.clone(),
        })
        .await
    {
        Ok(Ok(())) => {
            info!(
                "Graph data structure updated successfully via GraphServiceActor in update_graph"
            );

            #[cfg(feature = "gpu")]
            if let Some(gpu_addr) = state.get_gpu_compute_addr().await {
                match gpu_addr.send(GetGpuNodeData).await {
                    Ok(Ok(_nodes)) => {
                        debug!(
                            "GPU node data fetched successfully after graph update in update_graph"
                        );
                    }
                    Ok(Err(e)) => {
                        error!("Failed to get node data from GPU actor after update in update_graph: {}", e);
                    }
                    Err(e) => {
                        error!("Mailbox error getting node data from GPU actor after update in update_graph: {}", e);
                    }
                }
            }

            Ok(HttpResponse::Ok().json(json!({
                "status": "success",
                "message": "Graph updated successfully"
            })))
        }
        Err(e) => {
            error!("Failed to build graph: {}", e);
            Ok(HttpResponse::InternalServerError().json(json!({
                "status": "error",
                "message": format!("Failed to build graph: {}", e)
            })))
        }
        Ok(Err(e)) => {
            error!(
                "GraphServiceActor failed to build graph from metadata: {}",
                e
            );
            Ok(HttpResponse::InternalServerError().json(json!({
                "status": "error",
                "message": format!("Failed to build graph: {}", e)
            })))
        }
    }
}

// Configure routes using snake_case
pub fn config(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/files")
            .route("/process", web::post().to(fetch_and_process_files))
            .route("/get_content/{filename}", web::get().to(get_file_content))
            .route("/refresh_graph", web::post().to(refresh_graph))
            .route("/update_graph", web::post().to(update_graph)),
    );
}

#[cfg(test)]
mod content_visibility_tests {
    use super::serve_file_content;
    use actix_web::body::MessageBody;

    fn body(r: actix_web::HttpResponse) -> (u16, String) {
        let status = r.status().as_u16();
        let bytes = r.into_body().try_into_bytes().unwrap_or_default();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    fn vault() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Open.md"),
            "---\npublic: true\n---\n\nOpen body.\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("Secret.md"),
            "---\nowl-class: Secret\n---\n\nSecret body.\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("metadata.json"), "{}").unwrap();
        dir
    }

    #[test]
    fn a_hidden_page_reads_exactly_as_an_unknown_one() {
        let dir = vault();
        let hidden = body(serve_file_content(dir.path(), "Secret.md", None, true));
        let unknown = body(serve_file_content(
            dir.path(),
            "Secret.md.missing",
            None,
            true,
        ));
        assert_eq!(
            hidden.0, 404,
            "a hidden page must not be served: {}",
            hidden.1
        );
        assert_eq!(
            hidden.1.replace("Secret.md", "X"),
            unknown.1.replace("Secret.md.missing", "X"),
            "hidden and unknown must share one reply"
        );
        let json = body(serve_file_content(dir.path(), "metadata.json", None, true));
        assert_eq!(
            json.0, 404,
            "a non-page file is not served under the filter"
        );
    }

    /// ontomark's publication table through the call `get_content` makes. The
    /// server knows a page by its path in the mirror and has no vocabulary, so
    /// it may withhold a page the table publishes (a working page that says
    /// only `visibility: public`); it must never serve one the table holds
    /// back at that path.
    #[test]
    fn the_page_server_serves_nothing_ontomarks_table_holds_back() {
        let table: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../crates/vault-core/tests/fixtures/ontomark-visibility/cases.json"
        ))
        .unwrap();
        let cases = table["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 38);
        let (mut wrong, mut withheld) = (Vec::new(), Vec::new());
        for (i, case) in cases.iter().enumerate() {
            let text = |k: &str| case[k].as_str().unwrap();
            let public = case["public"].as_bool().unwrap();
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join(text("path"));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, format!("---\n{}---\nBody.\n", text("fields"))).unwrap();
            let served = serve_file_content(dir.path(), text("path"), None, true)
                .status()
                .is_success();
            match (served, public) {
                (true, false) => wrong.push(format!(
                    "case {}: {}/{} ({})",
                    i + 1,
                    text("vault"),
                    text("path"),
                    text("why")
                )),
                (false, true) => withheld.push(i + 1),
                _ => {}
            }
        }
        // Case 21 is a version 3 working page that says only `public: true`. The
        // path in a flat mirror does not name the vault, so the server cannot
        // hold it back; the mirror's own gate does
        // (`FileService::mirror_admits`, tested there).
        assert_eq!(
            wrong,
            ["case 21: working/X.md (a version 3 working page must state visibility: public (R7 finding 9))"]
        );
        assert_eq!(withheld, [19, 30], "working pages with visibility alone");
    }

    #[test]
    fn a_public_page_is_served_and_the_flag_off_serves_everything() {
        let dir = vault();
        let open = body(serve_file_content(dir.path(), "Open.md", None, true));
        assert_eq!(
            open,
            (200, "---\npublic: true\n---\n\nOpen body.\n".to_string())
        );
        let off = body(serve_file_content(dir.path(), "Secret.md", None, false));
        assert_eq!(
            off.0, 200,
            "PUBKEY_VISIBILITY_FILTER=0 keeps the old behaviour"
        );
    }
}
