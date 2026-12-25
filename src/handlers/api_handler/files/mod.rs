use crate::{error_json, ok_json};
use actix_web::{web, Error as ActixError, HttpResponse, Responder, Result};
use log::{debug, error, info};
use serde_json::json;
use std::sync::Arc;

use crate::handlers::admin_sync_handler::{pages_stored, sync_and_reload};
use crate::services::github_sync_service::GitHubSyncService;
use crate::services::markdown_mirror::SyncedPages;
use crate::AppState;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::utils::visibility_filter::HiddenLinks;

/// `POST /api/files/process`: sync the configured corpus and reload the graph.
/// The reply names the published pages the sync stored, and counts its errors in
/// `errors` when it met any.
pub async fn fetch_and_process_files(
    state: web::Data<AppState>,
    sync_service: web::Data<Arc<GitHubSyncService>>,
) -> Result<impl Responder> {
    match sync_and_reload(
        &sync_service,
        state.graph_service_addr.clone().recipient(),
        false,
    )
    .await
    .and_then(pages_stored)
    {
        Ok((pages, errors)) => {
            let mut reply = json!({ "status": "success", "processed_files": pages });
            if errors > 0 {
                reply["errors"] = json!(errors);
            }
            ok_json!(reply)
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
    state: web::Data<AppState>,
    sync_service: web::Data<Arc<GitHubSyncService>>,
    file_name: web::Path<String>,
    caller: crate::settings::OptionalAuth,
) -> HttpResponse {
    // Without a GitHub corpus nothing fills or follows the mirror, so whatever
    // lies there is no page of this server.
    let Some(mirror) = sync_service.mirror_pages() else {
        return file_not_found(&file_name);
    };
    // Asked for before the page is looked up, whatever the name.
    let graph = state
        .graph_service_addr
        .send(crate::actors::messages::GetGraphData)
        .await
        .ok()
        .and_then(|graph| {
            graph
                .map_err(|e| error!("No graph to judge a page by: {}", e))
                .ok()
        });
    let synced = sync_service
        .synced_pages_for(&file_name)
        .await
        .map_err(|e| error!("No sync record to judge a page by: {}", e))
        .ok();
    serve_mirrored_page(
        mirror,
        &file_name,
        graph.as_deref().zip(synced.as_ref()),
        caller.0.as_ref().map(|u| u.pubkey.as_str()),
        visionclaw_domain::utils::visibility_filter::filter_enabled(),
    )
}

/// Serve a page from the mirror only while its copy is the present text of a
/// page the loaded graph shows this caller. With no graph or no sync record
/// (`corpus` is `None`) nothing is served.
///
/// The reply leaves out the links to pages an anonymous reader may not see; the copy keeps them,
/// because the sync compares it with its page.
pub fn serve_mirrored_page(
    base_dir: &std::path::Path,
    file_name: &str,
    corpus: Option<(&GraphData, &SyncedPages)>,
    caller: Option<&str>,
    filter_on: bool,
) -> HttpResponse {
    let links = corpus.and_then(|(graph, _)| HiddenLinks::for_caller(graph, None, filter_on));
    serve_file_if(
        base_dir,
        file_name,
        caller,
        filter_on,
        &|content| {
            corpus.is_some_and(|(graph, synced)| {
                synced.shows(graph, file_name, content, |node| {
                    !filter_on
                        || visionclaw_domain::utils::visibility_filter::node_is_visible(
                            node, caller,
                        )
                })
            })
        },
        links.as_ref(),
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
/// parse, answers as missing (fail closed). So does a copy that `is_current` refuses.
fn serve_file_if(
    base_dir: &std::path::Path,
    file_name: &str,
    caller: Option<&str>,
    filter_on: bool,
    is_current: &dyn Fn(&str) -> bool,
    links: Option<&HiddenLinks>,
) -> HttpResponse {
    // SECURITY: Reject path traversal attempts
    if file_name.contains("..") || file_name.starts_with('/') || file_name.contains('\0') {
        error!("Path traversal attempt blocked");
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
                error!("Path traversal attempt blocked: resolved path escapes MARKDOWN_DIR");
                return HttpResponse::BadRequest().json(json!({
                    "status": "error",
                    "message": "Invalid file name"
                }));
            }
            std::fs::read_to_string(&canonical_path)
                .map_err(|e| error!("Failed to read a mirrored page: {}", e))
                .ok()
        }
        // No such page is an answer, not a fault, and no name goes to the log.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            error!("Failed to read a mirrored page: {}", e);
            None
        }
    };
    let text = content.as_deref().unwrap_or("");
    let current = is_current(text);
    let visible = (!filter_on || page_is_visible(file_name, text, caller)) && current;
    match content {
        Some(content) if visible => {
            let content = links.map_or_else(|| content.clone(), |links| links.cut(&content));
            HttpResponse::Ok().body(content)
        }
        _ => file_not_found(file_name),
    }
}

/// [`serve_file_if`] by the page's own text alone, for the tests of that reading.
#[cfg(test)]
pub(crate) fn serve_file_content(
    base_dir: &std::path::Path,
    file_name: &str,
    caller: Option<&str>,
    filter_on: bool,
) -> HttpResponse {
    serve_file_if(base_dir, file_name, caller, filter_on, &|_| true, None)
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

/// `POST /api/files/update_graph`: the same sync and reload, with the reply
/// this route has always given.
pub async fn update_graph(
    state: web::Data<AppState>,
    sync_service: web::Data<Arc<GitHubSyncService>>,
) -> Result<HttpResponse, ActixError> {
    match sync_and_reload(
        &sync_service,
        state.graph_service_addr.clone().recipient(),
        false,
    )
    .await
    .and_then(pages_stored)
    {
        Ok((_, errors)) => {
            let mut reply = json!({
                "status": "success",
                "message": "Graph updated successfully"
            });
            if errors > 0 {
                reply["errors"] = json!(errors);
            }
            Ok(HttpResponse::Ok().json(reply))
        }
        Err(e) => {
            error!("Failed to build graph: {}", e);
            Ok(HttpResponse::InternalServerError().json(json!({
                "status": "error",
                "message": format!("Failed to build graph: {}", e)
            })))
        }
    }
}

// Configure routes using snake_case
pub fn config(cfg: &mut web::ServiceConfig) {
    use crate::middleware::unsigned_write_audit::{Surface, UnsignedWriteAudit};
    use crate::middleware::RequireAuth;

    // `/process` and `/update_graph` reload the stored graph for everyone, so
    // they need a power user, like `/graph/update`,
    // and each reload is recorded.
    cfg.service(
        web::scope("/files")
            .service(
                web::resource("/process")
                    .wrap(UnsignedWriteAudit::new(Surface::CorpusReload))
                    .wrap(RequireAuth::power_user())
                    .route(web::post().to(fetch_and_process_files)),
            )
            .route("/get_content/{filename}", web::get().to(get_file_content))
            .route("/refresh_graph", web::post().to(refresh_graph))
            .service(
                web::resource("/update_graph")
                    .wrap(UnsignedWriteAudit::new(Surface::CorpusReload))
                    .wrap(RequireAuth::power_user())
                    .route(web::post().to(update_graph)),
            ),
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
            ["case 21: working/X.md (a version 3 working page must state visibility: public)"]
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
