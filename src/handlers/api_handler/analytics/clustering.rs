//! The one path behind `POST /analytics/clustering/run`: forward the method the caller asked
//! for to `ClusteringActor`, or fail the task with the reason. Nothing stands in for a GPU run
//! that did not happen, so a completed task always describes the named method.

use actix::Recipient;
use log::{error, info};

use super::state::CLUSTERING_TASKS;
use super::{Cluster, ClusteringRequest};
use crate::actors::messages::{PerformGPUClustering, WriteClusterAnalytics};
use crate::AppState;

const GPU_UNAVAILABLE: &str =
    "GPU compute not available. GPU is required for clustering; CPU fallback not available.";

/// Where a clustering run goes. Recipients, so a test can stand in for the GPU.
#[derive(Clone)]
pub(crate) struct ClusteringRoutes {
    pub run: Recipient<PerformGPUClustering>,
    pub write: Recipient<WriteClusterAnalytics>,
}

impl ClusteringRoutes {
    /// The routes of a running server, or `None` when the GPU manager never started.
    pub fn of(app_state: &AppState) -> Option<Self> {
        app_state.gpu_manager_addr.as_ref().map(|manager| Self {
            run: manager.clone().recipient(),
            write: manager.clone().recipient(),
        })
    }
}

/// Every method name the route accepts.
const ACCEPTED_METHODS: [&str; 8] = [
    "spectral",
    "hierarchical",
    "dbscan",
    "kmeans",
    "louvain",
    "leiden",
    "communities",
    "affinity",
];

/// The method that runs for a requested one, or `None` when the name is not accepted.
///
/// `spectral`, `hierarchical` and `affinity` are accepted names with no implementation: K-means
/// has always answered them, so K-means is what the reply and the task report.
pub(crate) fn effective_method(requested: &str) -> Option<&'static str> {
    match requested.to_ascii_lowercase().as_str() {
        "communities" | "leiden" => Some("leiden"),
        "louvain" => Some("louvain"),
        "dbscan" => Some("dbscan"),
        "kmeans" | "spectral" | "hierarchical" | "affinity" => Some("kmeans"),
        _ => None,
    }
}

/// Whether `method` groups nodes by position, and so owns `cluster_id`. Community methods own
/// `community_id` instead (ADR-031 D3).
fn is_spatial(method: &str) -> bool {
    matches!(method, "kmeans" | "dbscan")
}

pub(crate) async fn perform_clustering(
    routes: Option<&ClusteringRoutes>,
    request: &ClusteringRequest,
    task_id: &str,
) -> Result<Vec<Cluster>, String> {
    validate_clustering_params(request)?;
    let routes = routes.ok_or_else(|| GPU_UNAVAILABLE.to_string())?;

    // GPUManagerActor -> AnalyticsSupervisor -> ClusteringActor
    let msg = PerformGPUClustering {
        method: request.method.clone(),
        params: request.params.clone(),
        task_id: task_id.to_string(),
        automatic: false,
    };
    match routes.run.send(msg).await {
        Ok(Ok(clusters)) => Ok(clusters),
        Ok(Err(e)) => Err(format!("GPU clustering failed: {e}")),
        Err(e) => Err(format!("GPU compute actor unavailable: {e}")),
    }
}

/// Run `request` and record the outcome on its task. A failed run writes no analytics.
pub(crate) async fn run_task(
    routes: Option<&ClusteringRoutes>,
    request: &ClusteringRequest,
    task_id: &str,
) {
    let outcome = perform_clustering(routes, request, task_id).await;
    match &outcome {
        Ok(clusters) => {
            info!(
                "Clustering task {task_id}: {} returned {} clusters",
                request.method,
                clusters.len()
            );
            if effective_method(&request.method).is_some_and(is_spatial) {
                if let Some(routes) = routes {
                    routes.write.do_send(WriteClusterAnalytics {
                        clusters: clusters.clone(),
                    });
                }
            }
        }
        Err(e) => error!("Clustering task {task_id} ({}) failed: {e}", request.method),
    }

    let mut tasks = CLUSTERING_TASKS.lock().await;
    if let Some(task) = tasks.get_mut(task_id) {
        match outcome {
            Ok(clusters) => {
                task.status = "completed".to_string();
                task.progress = 1.0;
                task.clusters = Some(clusters);
            }
            Err(e) => {
                task.status = "failed".to_string();
                task.error = Some(e);
            }
        }
    }
}

fn validate_clustering_params(request: &ClusteringRequest) -> Result<(), String> {
    if effective_method(&request.method).is_none() {
        return Err(format!(
            "Unsupported clustering method: {}. Valid methods: {:?}",
            request.method, ACCEPTED_METHODS
        ));
    }

    match request.method.to_ascii_lowercase().as_str() {
        "kmeans" | "spectral" => {
            if let Some(num_clusters) = request.params.num_clusters {
                if !(2..=1000).contains(&num_clusters) {
                    return Err("num_clusters must be between 2 and 1000".to_string());
                }
            }
        }
        "dbscan" => {
            if let Some(eps) = request.params.eps {
                // No upper limit, as on /clustering/dbscan: eps is a distance in the layout, and
                // the useful range grows with the layout's size.
                if !(eps.is_finite() && eps > 0.0) {
                    return Err("eps must be a finite number above 0.0".to_string());
                }
            }
            if let Some(min_samples) = request.params.min_samples {
                if !(1..=1000).contains(&min_samples) {
                    return Err("min_samples must be between 1 and 1000".to_string());
                }
            }
        }
        "hierarchical" => {
            if let Some(threshold) = request.params.distance_threshold {
                if threshold <= 0.0 || threshold > 1.0 {
                    return Err("distance_threshold must be between 0.0 and 1.0".to_string());
                }
            }
        }
        "affinity" => {
            if let Some(damping) = request.params.damping {
                if damping <= 0.0 || damping >= 1.0 {
                    return Err("damping must be between 0.0 and 1.0 (exclusive)".to_string());
                }
            }
        }
        "louvain" | "leiden" | "communities" => {
            if let Some(resolution) = request.params.resolution {
                if resolution <= 0.0 || resolution > 10.0 {
                    return Err("resolution must be between 0.0 and 10.0".to_string());
                }
            }
        }
        _ => {}
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handlers::api_handler::analytics::ClusteringTask;
    use actix::prelude::*;
    use std::sync::{Arc, Mutex};

    /// Records what reached the GPU side and answers with one fixed cluster or an error.
    struct StubGpu {
        fail: bool,
        ran: Arc<Mutex<Vec<PerformGPUClustering>>>,
        writes: Arc<Mutex<usize>>,
    }

    impl Actor for StubGpu {
        type Context = Context<Self>;
    }

    impl Handler<PerformGPUClustering> for StubGpu {
        type Result = Result<Vec<Cluster>, String>;
        fn handle(&mut self, m: PerformGPUClustering, _: &mut Context<Self>) -> Self::Result {
            self.ran.lock().unwrap().push(m);
            if self.fail {
                return Err("kernel launch failed".into());
            }
            Ok(vec![Cluster {
                id: "1".into(),
                label: "Cluster 1".into(),
                node_count: 2,
                coherence: 1.0,
                color: "#000000".into(),
                keywords: vec![],
                nodes: vec![10, 11],
                centroid: None,
            }])
        }
    }

    impl Handler<WriteClusterAnalytics> for StubGpu {
        type Result = ();
        fn handle(&mut self, _: WriteClusterAnalytics, _: &mut Context<Self>) {
            *self.writes.lock().unwrap() += 1;
        }
    }

    struct Ran {
        task: ClusteringTask,
        messages: Vec<PerformGPUClustering>,
        writes: usize,
    }

    /// Drive the route's task body against a stub (`Some(fail)`) or no GPU manager (`None`).
    async fn run(method: &str, params: serde_json::Value, gpu: Option<bool>) -> Ran {
        let task_id = uuid::Uuid::new_v4().to_string();
        let request: ClusteringRequest =
            serde_json::from_value(serde_json::json!({ "method": method, "params": params }))
                .unwrap();
        CLUSTERING_TASKS.lock().await.insert(
            task_id.clone(),
            ClusteringTask {
                task_id: task_id.clone(),
                method: method.into(),
                status: "running".into(),
                progress: 0.0,
                started_at: 0,
                clusters: None,
                error: None,
            },
        );
        let (ran, writes) = (Arc::default(), Arc::default());
        let routes = gpu.map(|fail| {
            let addr = StubGpu {
                fail,
                ran: Arc::clone(&ran),
                writes: Arc::clone(&writes),
            }
            .start();
            ClusteringRoutes {
                run: addr.clone().recipient(),
                write: addr.recipient(),
            }
        });
        run_task(routes.as_ref(), &request, &task_id).await;
        // `do_send` is delivered on a later turn of the same arbiter.
        actix_rt::time::sleep(std::time::Duration::from_millis(20)).await;
        let task = CLUSTERING_TASKS.lock().await.remove(&task_id).unwrap();
        let messages = std::mem::take(&mut *ran.lock().unwrap());
        let writes = *writes.lock().unwrap();
        Ran {
            task,
            messages,
            writes,
        }
    }

    #[actix_rt::test]
    async fn each_panel_option_reaches_the_gpu_as_the_named_method_with_its_parameters() {
        for (option, params, effective) in [
            (
                "communities",
                serde_json::json!({"resolution": 2.5}),
                "leiden",
            ),
            ("kmeans", serde_json::json!({"numClusters": 12}), "kmeans"),
            (
                "dbscan",
                serde_json::json!({"eps": 4.5, "minSamples": 7}),
                "dbscan",
            ),
        ] {
            let r = run(option, params, Some(false)).await;
            assert_eq!(r.task.status, "completed");
            assert_eq!(r.messages.len(), 1, "{option}");
            assert_eq!(r.messages[0].method, option);
            assert_eq!(effective_method(option), Some(effective));
            let p = &r.messages[0].params;
            match option {
                "communities" => assert_eq!(p.resolution, Some(2.5)),
                "kmeans" => assert_eq!(p.num_clusters, Some(12)),
                _ => assert_eq!((p.eps, p.min_samples), (Some(4.5), Some(7))),
            }
        }
    }

    #[actix_rt::test]
    async fn dbscan_accepts_a_radius_that_suits_a_large_layout() {
        let r = run("dbscan", serde_json::json!({"eps": 15.0}), Some(false)).await;
        assert_eq!(r.task.status, "completed");
        assert_eq!(r.messages[0].params.eps, Some(15.0));
        for eps in [0.0, -1.0] {
            let r = run("dbscan", serde_json::json!({ "eps": eps }), Some(false)).await;
            assert_eq!(r.task.status, "failed");
            assert!(r.messages.is_empty());
        }
    }

    #[actix_rt::test]
    async fn without_a_gpu_manager_the_task_fails_and_nothing_is_written() {
        let r = run("communities", serde_json::json!({}), None).await;
        assert_eq!(r.task.status, "failed");
        assert!(r.task.clusters.is_none());
        assert!(r.task.error.unwrap().contains("GPU compute not available"));
        assert_eq!(r.writes, 0);
    }

    #[actix_rt::test]
    async fn a_gpu_error_fails_the_task_with_its_reason() {
        let r = run("kmeans", serde_json::json!({}), Some(true)).await;
        assert_eq!(r.task.status, "failed");
        assert!(r.task.error.unwrap().contains("kernel launch failed"));
        assert_eq!(r.writes, 0);
    }

    #[actix_rt::test]
    async fn only_the_spatial_methods_write_cluster_ids() {
        for (method, writes) in [
            ("kmeans", 1),
            ("dbscan", 1),
            ("spectral", 1),
            ("communities", 0),
            ("leiden", 0),
            ("louvain", 0),
        ] {
            let r = run(method, serde_json::json!({}), Some(false)).await;
            assert_eq!(r.writes, writes, "{method}");
        }
    }

    #[actix_rt::test]
    async fn accepted_names_keep_working_and_unknown_ones_fail_before_the_gpu() {
        for m in ACCEPTED_METHODS {
            assert!(effective_method(m).is_some(), "{m}");
        }
        for m in ["spectral", "hierarchical", "affinity"] {
            assert_eq!(effective_method(m), Some("kmeans"));
        }
        let r = run("tea-leaves", serde_json::json!({}), Some(false)).await;
        assert_eq!(r.task.status, "failed");
        assert!(r.messages.is_empty());
    }
}
