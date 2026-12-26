//! Anomaly Detection Actor - Handles anomaly detection algorithms

use actix::prelude::*;
use log::{error, info, warn};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use super::analytics_telemetry::{record_execution, AnalyticsKernel, ExecutionPath};
use super::shared::SharedGPUContext;
use crate::actors::messages::*;
use crate::services::node_analytics::{self, SharedNodeAnalytics};
use crate::utils::unified_gpu_compute::UnifiedGPUCompute;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnomalyNode {
    pub node_id: u32,
    pub anomaly_score: f32,
    pub reason: String,
    pub anomaly_type: String,
    pub severity: String,
    pub explanation: String,
    pub features: Vec<String>,
}

pub struct AnomalyDetectionActor {
    shared_context: Option<Arc<SharedGPUContext>>,

    /// Shared analytics store — populated after anomaly detection so the binary broadcast
    /// path can embed real anomaly_score values in V3 wire format (ADR-014 DL4 fix).
    node_analytics: Option<SharedNodeAnalytics>,
}

impl AnomalyDetectionActor {
    pub fn new() -> Self {
        Self {
            shared_context: None,
            node_analytics: None,
        }
    }
}

/// One finished detection. `scores[i]` belongs to graph node `node_ids[i]`: buffer slots are
/// translated here, once, so nothing downstream can take a slot for a node id.
pub(super) struct Detection {
    method: AnomalyDetectionMethod,
    scores: Vec<f32>,
    densities: Option<Vec<f32>>,
    /// Masked to the 26-bit space the V3 encoder looks node analytics up by.
    node_ids: Vec<u32>,
    /// `GraphData::numbering` of the graph these ids belong to.
    numbering: u64,
}

impl Detection {
    /// Run `params` on the resident graph. Blocking: call it off the async workers.
    fn run(uc: &mut UnifiedGPUCompute, params: &AnomalyParams) -> Result<Self, String> {
        let num_nodes = uc.num_nodes;
        if num_nodes == 0 {
            return Err("No nodes available for anomaly detection".to_string());
        }
        if usize::try_from(params.k_neighbors).is_ok_and(|k| k >= num_nodes) {
            return Err(format!(
                "k_neighbors ({}) must be less than total nodes ({})",
                params.k_neighbors, num_nodes
            ));
        }
        let node_ids = uc
            .slot_node_ids()
            .map_err(|e| format!("Failed to read the node id map: {e}"))?
            .into_iter()
            .map(|id| id & crate::utils::binary_protocol::NODE_ID_MASK)
            .collect();
        let numbering = uc.numbering;

        match params.method {
            AnomalyMethod::LocalOutlierFactor => {
                let run = uc
                    .detect_lof_outliers(params.k_neighbors, params.radius, params.threshold)
                    .map_err(|e| format!("GPU LOF detection failed: {e}"))?;
                record_execution(AnalyticsKernel::Lof, ExecutionPath::Gpu);
                Ok(Self {
                    method: AnomalyDetectionMethod::LOF,
                    scores: run.scores,
                    densities: Some(run.densities),
                    node_ids,
                    numbering,
                })
            }
            AnomalyMethod::ZScore => {
                // The feature is the distance from the layout's origin.
                let (x, y, z) = uc
                    .get_node_positions()
                    .map_err(|e| format!("Failed to get node positions for Z-score: {e}"))?;
                let feature: Vec<f32> = (0..num_nodes)
                    .map(|i| (x[i] * x[i] + y[i] * y[i] + z[i] * z[i]).sqrt())
                    .collect();
                Ok(Self {
                    method: AnomalyDetectionMethod::ZScore,
                    scores: uc
                        .run_zscore_anomaly_detection(&feature)
                        .map_err(|e| format!("GPU Z-Score detection failed: {e}"))?,
                    densities: None,
                    node_ids,
                    numbering,
                })
            }
        }
    }

    /// How far out a score is: LOF as it stands, a Z-score whichever side of the mean it is on.
    fn magnitude(&self, score: f32) -> f32 {
        match self.method {
            AnomalyDetectionMethod::ZScore => score.abs(),
            _ => score,
        }
    }

    /// The nodes above `threshold`, by graph id. `anomaly_score` keeps a Z-score's sign.
    fn anomalies(&self, threshold: f32) -> Vec<AnomalyNode> {
        let lof = matches!(self.method, AnomalyDetectionMethod::LOF);
        self.node_ids
            .iter()
            .zip(&self.scores)
            .filter(|&(_, &score)| self.magnitude(score) > threshold)
            .map(|(&node_id, &score)| {
                let (name, anomaly_type, feature, high) = if lof {
                    ("LOF score", "outlier", "lof_score", 3.0)
                } else {
                    ("Z-score", "statistical_outlier", "z_score", 2.0)
                };
                let magnitude = self.magnitude(score);
                AnomalyNode {
                    node_id,
                    anomaly_score: score,
                    reason: format!("{name} {magnitude:.3} exceeds threshold {threshold:.3}"),
                    anomaly_type: anomaly_type.to_string(),
                    severity: if magnitude > threshold * high {
                        "high"
                    } else {
                        "medium"
                    }
                    .to_string(),
                    explanation: format!("{name} {score:.3}"),
                    features: vec![feature.to_string()],
                }
            })
            .collect()
    }

    /// Write every node's wire score. Nodes dropped from this run must not keep an earlier
    /// run's score, so all entries are reset first.
    fn publish(
        &self,
        map: &mut std::collections::HashMap<u32, crate::utils::binary_protocol::NodeAnalytics>,
        threshold: f32,
    ) {
        for entry in map.values_mut() {
            entry.anomaly = 0.0;
        }
        for (&node_id, &score) in self.node_ids.iter().zip(&self.scores) {
            map.entry(node_id).or_default().anomaly =
                wire_anomaly_score(self.magnitude(score), threshold);
        }
    }

    pub(super) fn into_result(self, threshold: f32, computation_time_ms: u64) -> AnomalyResult {
        let anomalies = self.anomalies(threshold);
        let magnitudes = || anomalies.iter().map(|a| a.anomaly_score.abs());
        let stats = AnomalyDetectionStats {
            total_nodes_analyzed: self.scores.len() as u32,
            anomalies_found: anomalies.len(),
            detection_threshold: threshold,
            computation_time_ms,
            method: self.method.clone(),
            average_anomaly_score: if anomalies.is_empty() {
                0.0
            } else {
                magnitudes().sum::<f32>() / anomalies.len() as f32
            },
            max_anomaly_score: magnitudes().fold(0.0, f32::max),
            min_anomaly_score: magnitudes().fold(f32::INFINITY, f32::min),
        };
        let (lof_scores, zscore_values) = match self.method {
            AnomalyDetectionMethod::ZScore => (None, Some(self.scores)),
            _ => (Some(self.scores), None),
        };
        AnomalyResult {
            lof_scores,
            local_densities: self.densities,
            zscore_values,
            anomaly_threshold: threshold,
            num_anomalies: anomalies.len(),
            anomalies,
            stats,
            method: self.method,
            threshold,
        }
    }
}

/// Run `params` on the resident graph, off the async workers: the engine lock is a std Mutex held
/// across GPU work.
pub(super) async fn detect(
    context: Arc<SharedGPUContext>,
    params: AnomalyParams,
) -> Result<Detection, String> {
    tokio::task::spawn_blocking(move || {
        let mut unified_compute = match context.unified_compute.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                warn!("Anomaly detection: GPU mutex was poisoned, recovering");
                poisoned.into_inner()
            }
        };
        Detection::run(&mut unified_compute, &params)
    })
    .await
    .map_err(|e| format!("GPU blocking task panicked: {e}"))
    .and_then(|result| result)
    .inspect_err(|e| error!("Anomaly detection: {e}"))
}

impl Default for AnomalyDetectionActor {
    fn default() -> Self {
        Self::new()
    }
}

impl Actor for AnomalyDetectionActor {
    type Context = Context<Self>;

    fn started(&mut self, _ctx: &mut Self::Context) {
        info!("Anomaly Detection Actor started");
    }

    fn stopped(&mut self, _ctx: &mut Self::Context) {
        info!("Anomaly Detection Actor stopped");
    }
}

// === Message Handlers ===

impl Handler<RunAnomalyDetection> for AnomalyDetectionActor {
    type Result = ResponseActFuture<Self, Result<AnomalyResult, String>>;

    fn handle(&mut self, msg: RunAnomalyDetection, _ctx: &mut Self::Context) -> Self::Result {
        info!(
            "AnomalyDetectionActor: Anomaly detection request received for method {:?}",
            msg.params.method
        );

        let Some(shared_ctx) = self.shared_context.clone() else {
            error!("AnomalyDetectionActor: GPU not initialized for anomaly detection");
            return Box::pin(actix::fut::ready(Err("GPU not initialized".to_string())));
        };
        let params = msg.params;
        let threshold = params.threshold;
        let node_analytics = self.node_analytics.clone();

        let detection = async move {
            let started = std::time::Instant::now();
            let detection = detect(shared_ctx, params).await?;

            // ADR-014 DL4 / ADR-031 D3-D4: this actor is the single writer of
            // node_analytics.anomaly.
            if let Some(ref table) = node_analytics {
                node_analytics::publish(table, detection.numbering, |map| {
                    detection.publish(map, threshold)
                })?;
            }
            let result = detection.into_result(threshold, started.elapsed().as_millis() as u64);
            info!(
                "AnomalyDetectionActor: GPU {:?} detection found {} anomalies in {} ms",
                result.method, result.num_anomalies, result.stats.computation_time_ms
            );
            Ok(result)
        };
        Box::pin(detection.into_actor(self))
    }
}

impl Handler<SetSharedGPUContext> for AnomalyDetectionActor {
    type Result = Result<(), String>;

    fn handle(&mut self, msg: SetSharedGPUContext, _ctx: &mut Self::Context) -> Self::Result {
        info!("AnomalyDetectionActor: Received SharedGPUContext from ResourceActor");
        self.shared_context = Some(msg.context);

        info!("AnomalyDetectionActor: SharedGPUContext stored successfully");
        Ok(())
    }
}

impl Handler<SetNodeAnalytics> for AnomalyDetectionActor {
    type Result = ();

    fn handle(&mut self, msg: SetNodeAnalytics, _ctx: &mut Self::Context) {
        info!("AnomalyDetectionActor: Received shared node_analytics map");
        self.node_analytics = Some(msg.node_analytics);
    }
}

/// The anomaly value the V3 wire carries for a raw detector score: `0.0` for a node the run
/// does not flag (`score <= threshold`), else a severity ramp in `(0, 1]` reaching 1.0 at three
/// times the threshold (the "high" severity cut). Raw LOF scores sit near 1.0 for inliers, and
/// the client paints any wire anomaly above 0.01 red, so writing them unchanged turned every node
/// red.
fn wire_anomaly_score(score: f32, threshold: f32) -> f32 {
    if !score.is_finite() || score <= threshold {
        return 0.0;
    }
    if threshold <= 0.0 {
        return score.clamp(0.05, 1.0);
    }
    ((score - threshold) / (2.0 * threshold)).clamp(0.05, 1.0)
}

#[cfg(test)]
mod wire_score_tests {
    use super::wire_anomaly_score;

    #[test]
    fn inliers_and_threshold_hits_read_zero() {
        assert_eq!(wire_anomaly_score(1.0, 1.5), 0.0);
        assert_eq!(wire_anomaly_score(1.5, 1.5), 0.0);
        assert_eq!(wire_anomaly_score(f32::NAN, 1.5), 0.0);
    }

    #[test]
    fn outliers_ramp_above_the_client_cut_to_one() {
        let just_over = wire_anomaly_score(1.51, 1.5);
        assert!(just_over > 0.01, "must clear the client's 0.01 overlay cut");
        assert!(wire_anomaly_score(3.0, 1.5) > just_over);
        assert_eq!(wire_anomaly_score(4.5, 1.5), 1.0);
        assert_eq!(wire_anomaly_score(40.0, 1.5), 1.0);
    }

    #[test]
    fn a_non_positive_threshold_still_bounds_the_score() {
        assert_eq!(wire_anomaly_score(7.0, 0.0), 1.0);
        assert_eq!(wire_anomaly_score(0.0, 0.0), 0.0);
    }
}

#[cfg(test)]
mod graph_id_tests {
    use super::*;

    /// Slots 0..4 hold graph nodes 10, 11, 20 and 21; the outlier is in slot 2.
    fn detection(method: AnomalyDetectionMethod, scores: [f32; 4]) -> Detection {
        Detection {
            method,
            scores: scores.to_vec(),
            densities: None,
            node_ids: vec![10, 11, 20, 21],
            numbering: 0,
        }
    }

    #[test]
    fn every_method_names_graph_nodes_not_buffer_slots() {
        for (method, scores, signed) in [
            (AnomalyDetectionMethod::LOF, [1.0, 1.1, 4.0, 0.9], 4.0),
            (AnomalyDetectionMethod::ZScore, [0.1, 0.2, -4.0, 0.3], -4.0),
        ] {
            let run = detection(method, scores);
            let mut map = std::collections::HashMap::from([(
                99,
                crate::utils::binary_protocol::NodeAnalytics {
                    anomaly: 0.7,
                    ..Default::default()
                },
            )]);
            run.publish(&mut map, 1.5);
            assert!(map[&20].anomaly > 0.0);
            assert!([10, 11, 21].iter().all(|id| map[id].anomaly == 0.0));
            assert!(!map.contains_key(&2), "a slot is not a node");
            assert_eq!(map[&99].anomaly, 0.0, "a stale score is cleared");

            let result = run.into_result(1.5, 0);
            let found: Vec<(u32, f32)> = result
                .anomalies
                .iter()
                .map(|a| (a.node_id, a.anomaly_score))
                .collect();
            assert_eq!(found, vec![(20, signed)]);
            assert_eq!(result.stats.max_anomaly_score, 4.0);
        }
    }

    #[test]
    #[ignore = "needs GPU: real CUDA device + compiled PTX (run with --ignored)"]
    fn a_planted_outlier_comes_back_under_its_graph_id() {
        use super::super::clustering_actor::gpu_fixture::{context, lcg};
        let mut seed = 3u64;
        let mut points: Vec<[f32; 3]> = (0..400)
            .map(|_| [0; 3].map(|_: i32| (lcg(&mut seed) - 0.5) * 200.0))
            .collect();
        points[7] = [390.0, 390.0, 390.0];
        let ids: Vec<u32> = (0..400).map(|slot| 5_000 + slot * 3).collect();
        let ctx = context(&ids, &points, &[(0, 1)]);
        let mut uc = ctx.unified_compute.lock().unwrap();
        for method in [AnomalyMethod::LocalOutlierFactor, AnomalyMethod::ZScore] {
            let params = AnomalyParams {
                method,
                k_neighbors: 20,
                radius: None,
                feature_data: None,
                threshold: 2.0,
            };
            let found = Detection::run(&mut uc, &params).unwrap().anomalies(2.0);
            assert!(
                found.iter().any(|a| a.node_id == 5_021),
                "{:?}",
                params.method
            );
            assert!(found.iter().all(|a| ids.contains(&a.node_id)));
        }
    }
}
