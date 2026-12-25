use actix_web::{web, HttpResponse, Result};
use log::{info, warn};
use std::collections::HashMap;
use std::sync::PoisonError;
use uuid::Uuid;

use crate::AppState;
use crate::{not_found, ok_json};

use super::clustering::{effective_method, run_task, ClusteringRoutes};
use super::insights_handlers::latest_clusters_in;
use super::params_handlers::set_focus;
use super::state::CLUSTERING_TASKS;
use super::types::{
    Cluster, ClusterFocusRequest, ClusteringRequest, ClusteringResponse, ClusteringStatusResponse,
    ClusteringTask, FocusRegion, SetFocusRequest,
};

pub async fn run_clustering(
    _auth: crate::settings::auth_extractor::AuthenticatedUser,
    app_state: web::Data<AppState>,
    request: web::Json<ClusteringRequest>,
) -> Result<HttpResponse> {
    info!(
        "Starting clustering analysis with method: {}",
        request.method
    );

    let task_id = Uuid::new_v4().to_string();
    // What will run, not what was typed: `communities` is Leiden, `spectral` is K-means. An
    // unknown name is kept as sent; its task fails validation and says so.
    let method =
        effective_method(&request.method).map_or_else(|| request.method.clone(), str::to_string);

    let task = ClusteringTask {
        task_id: task_id.clone(),
        method: method.clone(),
        status: "running".to_string(),
        progress: 0.0,
        started_at: chrono::Utc::now().timestamp() as u64,
        numbering: numbering_now(&app_state),
        clusters: None,
        error: None,
    };
    CLUSTERING_TASKS.lock().await.insert(task_id.clone(), task);

    let routes = ClusteringRoutes::of(&app_state);
    let request = request.into_inner();
    let running = task_id.clone();
    tokio::spawn(async move { run_task(routes.as_ref(), &request, &running).await });

    ok_json!(ClusteringResponse {
        success: true,
        clusters: None,
        method: Some(method),
        execution_time_ms: None,
        task_id: Some(task_id),
        error: None,
    })
}

pub async fn get_clustering_status(
    query: web::Query<HashMap<String, String>>,
) -> Result<HttpResponse> {
    let task_id = query.get("task_id");

    if let Some(task_id) = task_id {
        let tasks = CLUSTERING_TASKS.lock().await;
        if let Some(task) = tasks.get(task_id) {
            return ok_json!(ClusteringStatusResponse {
                success: true,
                task_id: Some(task.task_id.clone()),
                status: task.status.clone(),
                progress: task.progress,
                method: Some(task.method.clone()),
                started_at: Some(task.started_at.to_string()),
                estimated_completion: None, // Nobody can tell.
                error: task.error.clone(),
            });
        }
    }

    Ok(HttpResponse::NotFound().json(ClusteringStatusResponse {
        success: false,
        task_id: None,
        status: "not_found".to_string(),
        progress: 0.0,
        method: None,
        started_at: None,
        estimated_completion: None,
        error: Some("Task not found".to_string()),
    }))
}

const NO_CLUSTER: &str = "Cluster not found or no centroid available";

/// The cluster `id` of the newest run, or what to say instead. Ids repeat from run to run, so no
/// older run answers for the newest. That the graph has changed is said of the run, whatever
/// cluster was asked for: that a hidden one existed stays unsaid.
fn cluster_to_focus<'a>(
    tasks: impl Iterator<Item = &'a ClusteringTask>,
    numbering: u64,
    id: &str,
) -> std::result::Result<Cluster, &'static str> {
    let clusters = latest_clusters_in(tasks, numbering).unwrap_or(Err(NO_CLUSTER))?;
    let found = clusters.iter().find(|c| c.id == id);
    found.cloned().ok_or(NO_CLUSTER)
}

pub async fn focus_cluster(
    auth: crate::settings::auth_extractor::AuthenticatedUser,
    app_state: web::Data<AppState>,
    request: web::Json<ClusterFocusRequest>,
) -> Result<HttpResponse> {
    info!("Focusing on cluster: {}", request.cluster_id);
    let numbering = numbering_now(&app_state);

    let tasks = CLUSTERING_TASKS.lock().await;
    let cluster = cluster_to_focus(tasks.values(), numbering, &request.cluster_id);
    drop(tasks);
    // ADR-060: the task store is shared, so the cluster is narrowed to this caller's view; a
    // cluster with no visible member answers as one that does not exist, and the centroid is
    // taken over the visible members only. No graph, or one whose numbers mean other pages than at
    // the run, means no decision: treat it as not found.
    let cluster = match cluster {
        Ok(c) => {
            let one = std::slice::from_ref(&c);
            match caller_clusters(&app_state, &auth.pubkey, one, numbering).await {
                Some(Some((mut gated, _))) => gated.pop().ok_or(NO_CLUSTER),
                Some(None) => Ok(c),
                None => Err(NO_CLUSTER),
            }
        }
        Err(reason) => Err(reason),
    };

    if let Ok(cluster) = &cluster {
        if let Some(centroid) = cluster.centroid {
            let focus_request = SetFocusRequest {
                node_id: None,
                region: Some(FocusRegion {
                    center_x: centroid[0],
                    center_y: centroid[1],
                    center_z: centroid[2],
                    radius: request.zoom_level.unwrap_or(5.0),
                }),
                radius: Some(request.zoom_level.unwrap_or(5.0)),
                intensity: Some(1.0),
            };

            let focus_response = set_focus(auth, app_state, web::Json(focus_request)).await?;
            return Ok(focus_response);
        }
    }

    let reason = cluster.err().unwrap_or(NO_CLUSTER);
    ok_json!(super::types::FocusResponse {
        success: true,
        focus_node: None,
        focus_region: None,
        error: Some(reason.to_string()),
    })
}

pub async fn cancel_clustering(
    _auth: crate::settings::auth_extractor::AuthenticatedUser,
    query: web::Query<HashMap<String, String>>,
) -> Result<HttpResponse> {
    let task_id = query.get("task_id");

    if let Some(task_id) = task_id {
        info!("Canceling clustering task: {}", task_id);

        let mut tasks = CLUSTERING_TASKS.lock().await;
        if let Some(task) = tasks.get_mut(task_id) {
            task.status = "cancelled".to_string();
            task.error = Some("Cancelled by user".to_string());

            return ok_json!(serde_json::json!({
                "success": true,
                "message": "Task cancelled successfully",
                "task_id": task_id
            }));
        }
    }

    not_found!("Task not found or not cancellable")
}

/// POST /analytics/clustering/dbscan
///
/// Runs standalone DBSCAN clustering as an analytics algorithm.
/// Request body: `{ "epsilon": 0.5, "minPoints": 5 }`
pub async fn run_dbscan_clustering(
    auth: crate::settings::auth_extractor::AuthenticatedUser,
    app_state: web::Data<AppState>,
    request: web::Json<serde_json::Value>,
) -> Result<HttpResponse> {
    let body = request.into_inner();

    let epsilon = body
        .get("epsilon")
        .and_then(|v| v.as_f64())
        .map(|v| v as f32)
        .unwrap_or(0.5);

    let min_points = body
        .get("minPoints")
        .or_else(|| body.get("min_points"))
        .and_then(|v| v.as_u64())
        .map(|v| v as u32)
        .unwrap_or(5);

    if epsilon <= 0.0 {
        return ok_json!(serde_json::json!({
            "success": false,
            "error": "epsilon must be positive"
        }));
    }
    if min_points == 0 {
        return ok_json!(serde_json::json!({
            "success": false,
            "error": "minPoints must be at least 1"
        }));
    }

    info!(
        "Analytics DBSCAN clustering: epsilon={}, minPoints={}",
        epsilon, min_points
    );

    let task_id = Uuid::new_v4().to_string();

    if let Some(gpu_manager) = app_state.gpu_manager_addr.as_ref() {
        use crate::actors::messages::{DBSCANParams, RunDBSCAN};

        let numbering = numbering_now(&app_state);
        let msg = RunDBSCAN {
            params: DBSCANParams {
                epsilon,
                min_points,
            },
        };

        match gpu_manager.send(msg).await {
            Ok(Ok(result)) => {
                // Store as a clustering task for status tracking
                {
                    let task = ClusteringTask {
                        task_id: task_id.clone(),
                        method: "dbscan".to_string(),
                        status: "completed".to_string(),
                        progress: 1.0,
                        started_at: chrono::Utc::now().timestamp() as u64,
                        numbering,
                        clusters: Some(result.clusters.clone()),
                        error: None,
                    };
                    let mut tasks = CLUSTERING_TASKS.lock().await;
                    tasks.insert(task_id.clone(), task);
                }

                // ADR-060: the stored task keeps the full result (it is shared); what this
                // caller receives is their view of it, and the counts are taken over that view.
                let Some(view) =
                    caller_clusters(&app_state, &auth.pubkey, &result.clusters, numbering).await
                else {
                    return ok_json!(serde_json::json!({
                        "success": false,
                        "method": "dbscan",
                        "error": "The graph is not available or changed during the run; try again"
                    }));
                };
                let (clusters, stats) = match view {
                    Some((clusters, visible_nodes)) => {
                        let sizes: Vec<usize> = clusters.iter().map(|c| c.nodes.len()).collect();
                        let clustered: usize = sizes.iter().sum();
                        let stats = serde_json::json!({
                            "totalNodes": visible_nodes,
                            "numClusters": clusters.len(),
                            "numNoisePoints": visible_nodes.saturating_sub(clustered),
                            "largestClusterSize": sizes.iter().max().copied().unwrap_or(0),
                            "smallestClusterSize": sizes.iter().min().copied().unwrap_or(0),
                            "averageClusterSize": if sizes.is_empty() { 0.0 } else { clustered as f32 / sizes.len() as f32 },
                            "computationTimeMs": result.stats.computation_time_ms
                        });
                        (clusters, stats)
                    }
                    None => (
                        result.clusters.clone(),
                        serde_json::json!({
                            "totalNodes": result.stats.total_nodes,
                            "numClusters": result.stats.num_clusters,
                            "numNoisePoints": result.stats.num_noise_points,
                            "largestClusterSize": result.stats.largest_cluster_size,
                            "smallestClusterSize": result.stats.smallest_cluster_size,
                            "averageClusterSize": result.stats.average_cluster_size,
                            "computationTimeMs": result.stats.computation_time_ms
                        }),
                    ),
                };

                ok_json!(serde_json::json!({
                    "success": true,
                    "taskId": task_id,
                    "method": "dbscan",
                    "epsilon": epsilon,
                    "minPoints": min_points,
                    "numClusters": stats["numClusters"],
                    "numNoisePoints": stats["numNoisePoints"],
                    "clusters": clusters.iter().map(|c| serde_json::json!({
                        "id": c.id,
                        "label": c.label,
                        "nodeCount": c.node_count,
                        "coherence": c.coherence,
                        "nodes": c.nodes,
                        "centroid": c.centroid,
                        "color": c.color,
                        "keywords": c.keywords,
                    })).collect::<Vec<_>>(),
                    "stats": stats,
                    "gpuAccelerated": true
                }))
            }
            Ok(Err(e)) => {
                warn!("DBSCAN clustering failed: {}", e);
                ok_json!(serde_json::json!({
                    "success": false,
                    "method": "dbscan",
                    "error": format!("DBSCAN clustering failed: {}", e)
                }))
            }
            Err(e) => {
                warn!("GPU actor communication error: {}", e);
                ok_json!(serde_json::json!({
                    "success": false,
                    "error": "GPU compute actor unavailable"
                }))
            }
        }
    } else {
        ok_json!(serde_json::json!({
            "success": false,
            "error": "GPU compute not available"
        }))
    }
}

/// The present `GraphData::numbering`.
pub(super) fn numbering_now(app_state: &AppState) -> u64 {
    let table = app_state.node_analytics.read();
    table.unwrap_or_else(PoisonError::into_inner).numbering()
}

/// `clusters` of a graph of this `numbering`, as `pubkey` may see them. `None` when the graph
/// cannot be read or has other numbers by now (no visibility decision is possible); `Some(None)`
/// when the caller sees the whole graph (unchanged);
/// `Some(Some((clusters, visible node count)))` otherwise. Cluster members are node ids
/// (DBSCAN translates GPU indices), so they are filtered by id ([`CallerGate::ids`]).
///
/// [`CallerGate::ids`]: crate::handlers::graph_access::CallerGate::ids
async fn caller_clusters(
    app_state: &web::Data<AppState>,
    pubkey: &str,
    clusters: &[Cluster],
    numbering: u64,
) -> Option<Option<(Vec<Cluster>, usize)>> {
    let supervisor = &app_state.graph_service_addr;
    let graph = crate::handlers::graph_access::graph_numbered(supervisor, numbering)
        .await
        .map_err(|e| warn!("clustering: no graph for the visibility gate: {e}"))
        .ok()?;
    let gate = crate::handlers::graph_access::gate_for_graph(&graph, Some(pubkey));
    Some(gate.map(|gate| {
        (
            super::visible_analytics::gate_clusters(clusters, &gate),
            gate.view().nodes.len(),
        )
    }))
}

#[cfg(test)]
mod focus_tests {
    use super::*;

    #[test]
    fn focus_takes_a_cluster_from_the_newest_run_only() {
        let run = |started_at: u64, numbering, ids: &[&str]| {
            let clusters = ids.iter().map(|id| Cluster {
                id: id.to_string(),
                label: format!("{id} of {started_at}"),
                node_count: 1,
                coherence: 1.0,
                color: "#000000".into(),
                keywords: vec![],
                nodes: vec![1],
                centroid: None,
            });
            ClusteringTask {
                task_id: started_at.to_string(),
                method: "kmeans".into(),
                status: "completed".into(),
                progress: 1.0,
                started_at,
                numbering,
                clusters: Some(clusters.collect()),
                error: None,
            }
        };
        let runs = [run(1, 0, &["0", "1"]), run(2, 0, &["0"])];
        let focus = |numbering, id| cluster_to_focus(runs.iter(), numbering, id).map(|c| c.label);
        assert_eq!(focus(0, "0").unwrap(), "0 of 2");
        assert_eq!(focus(0, "1"), Err(NO_CLUSTER), "only an older run has it");
        let outdated = super::super::insights_handlers::CLUSTERS_ARE_OUTDATED;
        for id in ["0", "1", "7"] {
            assert_eq!(focus(1, id), Err(outdated));
        }
        assert!(cluster_to_focus([].iter(), 0, "0").is_err());
    }
}

/// Consumer audit: `/clustering/status` must never carry node ids, even
/// though the stored task does. A verdict test: it passes against the
/// current code and fails the moment the reply starts echoing `clusters`.
#[cfg(test)]
mod status_verdict_tests {
    use super::*;

    #[actix_rt::test]
    async fn a_running_task_promises_no_time() {
        let task_id = "status-running-task".to_string();
        let task = ClusteringTask {
            task_id: task_id.clone(),
            method: "dbscan".into(),
            status: "running".into(),
            progress: 0.0,
            started_at: 0,
            numbering: 0,
            clusters: None,
            error: None,
        };
        CLUSTERING_TASKS.lock().await.insert(task_id.clone(), task);
        let query = HashMap::from([("task_id".to_string(), task_id.clone())]);
        let reply = get_clustering_status(web::Query(query)).await.unwrap();
        CLUSTERING_TASKS.lock().await.remove(&task_id);
        let body = actix_web::body::to_bytes(reply.into_body()).await.unwrap();
        let said: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(said["data"]["status"], "running");
        assert!(said["data"]["estimatedCompletion"].is_null(), "{said}");
    }

    #[actix_rt::test]
    async fn status_reply_never_carries_the_stored_cluster_members() {
        let task_id = "status-verdict-task".to_string();
        CLUSTERING_TASKS.lock().await.insert(
            task_id.clone(),
            ClusteringTask {
                task_id: task_id.clone(),
                method: "dbscan".into(),
                status: "completed".into(),
                progress: 1.0,
                started_at: 0,
                numbering: 0,
                clusters: Some(vec![Cluster {
                    id: "c0".into(),
                    label: "Private Page Cluster".into(),
                    node_count: 1,
                    coherence: 1.0,
                    color: "#000000".into(),
                    keywords: vec!["private-page".into()],
                    nodes: vec![424_242],
                    centroid: Some([1.0, 2.0, 3.0]),
                }]),
                error: None,
            },
        );

        let mut q = HashMap::new();
        q.insert("task_id".to_string(), task_id.clone());
        let resp = get_clustering_status(web::Query(q)).await.unwrap();
        let body = actix_web::body::to_bytes(resp.into_body()).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        CLUSTERING_TASKS.lock().await.remove(&task_id);

        // ok_json! wraps the reply in StandardResponse; the task fields sit in `data`.
        let keys: Vec<&str> = json["data"]
            .as_object()
            .expect("status reply carries a data object")
            .keys()
            .map(String::as_str)
            .collect();
        for k in &keys {
            assert!(
                [
                    "success",
                    "taskId",
                    "task_id",
                    "status",
                    "progress",
                    "method",
                    "startedAt",
                    "started_at",
                    "estimatedCompletion",
                    "estimated_completion",
                    "error"
                ]
                .contains(k),
                "status reply grew a field `{k}`; if it carries cluster data it must be \
                 gated with caller_gate like /dbscan and /focus"
            );
        }
        let text = String::from_utf8(body.to_vec()).unwrap();
        for leak in ["424242", "Private Page Cluster", "private-page"] {
            assert!(!text.contains(leak), "status reply leaked `{leak}`: {text}");
        }
    }
}
