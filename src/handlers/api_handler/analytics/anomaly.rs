use chrono::Utc;
use log::{debug, error, info};
use uuid::Uuid;

use super::{Anomaly, AnomalyStats, ANOMALY_STATE};
use crate::actors::messages::{
    AnomalyDetectionMethod, AnomalyMethod, AnomalyParams, RunAnomalyDetection,
};
use crate::utils::result_helpers::safe_json_number;
use crate::AppState;

/// Request body for `POST /analytics/anomaly/detect` — runs GPU graph-structural
/// anomaly detection (LOF / Z-score) and writes node_analytics.anomaly via the
/// single-writer AnomalyDetectionActor. Distinct from the agent-health heuristic
/// at `/anomaly/toggle`, which scores agent telemetry, not graph topology.
///
/// Without `radius` LOF takes the exact `kNeighbors` (default 20, at most 32 used) nearest nodes
/// at any distance, so the request need not know the layout's scale.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnomalyDetectRequest {
    pub method: String,
    pub k_neighbors: Option<i32>,
    pub radius: Option<f32>,
    pub feature_data: Option<Vec<f32>>,
    pub threshold: Option<f32>,
}

pub async fn run_gpu_anomaly_detection(
    app_state: &actix_web::web::Data<AppState>,
    method: &str,
    k_neighbors: Option<i32>,
    radius: Option<f32>,
    feature_data: Option<Vec<f32>>,
    threshold: Option<f32>,
) -> Result<Vec<Anomaly>, String> {
    info!("Running GPU anomaly detection with method: {}", method);

    // Route through GPUManagerActor → AnalyticsSupervisor → AnomalyDetectionActor
    // (not ForceComputeActor which only stubs anomaly detection)
    let gpu_addr = app_state
        .gpu_manager_addr
        .as_ref()
        .ok_or_else(|| "GPU manager actor not available".to_string())?;

    let anomaly_method = match method {
        "lof" | "local_outlier_factor" => AnomalyMethod::LocalOutlierFactor,
        "zscore" | "z_score" => AnomalyMethod::ZScore,
        _ => return Err(format!("Unsupported anomaly detection method: {}", method)),
    };

    let params = AnomalyParams {
        method: anomaly_method.clone(),
        k_neighbors: k_neighbors.unwrap_or(20),
        radius,
        feature_data: feature_data.clone(),
        threshold: threshold.unwrap_or(match anomaly_method {
            AnomalyMethod::LocalOutlierFactor => 1.5,
            AnomalyMethod::ZScore => 2.0,
        }),
    };

    validate_anomaly_params(&params)?;

    let msg = RunAnomalyDetection { params };

    match gpu_addr.send(msg).await {
        Ok(Ok(result)) => {
            info!(
                "GPU anomaly detection completed: {} anomalies found",
                result.num_anomalies
            );
            // ADR-031 D3/D4 single-writer: node_analytics.anomaly is populated
            // exclusively by AnomalyDetectionActor (masked graph-node-id key, stale
            // reset) while it runs the GPU kernels. The previous write here keyed by
            // the raw enumerate index (unmasked GPU buffer position) and so never
            // matched the V3 encoder's masked lookup — a silent no-op, now removed.
            Ok(anomalies_from(&result))
        }
        Ok(Err(e)) => {
            error!("GPU anomaly detection failed: {}", e);
            Err(e)
        }
        Err(e) => {
            error!("GPU actor mailbox error: {}", e);
            Err(format!("Failed to communicate with GPU actor: {}", e))
        }
    }
}

pub async fn cleanup_old_anomalies() {
    let mut state = ANOMALY_STATE.lock().await;
    let current_time = Utc::now().timestamp() as u64;
    let retention_period = 3600;

    let initial_count = state.anomalies.len();
    state
        .anomalies
        .retain(|anomaly| current_time - anomaly.timestamp < retention_period);
    let removed_count = initial_count - state.anomalies.len();

    if removed_count > 0 {
        debug!("Cleaned up {} old anomalies", removed_count);

        let mut new_stats = AnomalyStats::default();
        for anomaly in &state.anomalies {
            match anomaly.severity.as_str() {
                "critical" => new_stats.critical += 1,
                "high" => new_stats.high += 1,
                "medium" => new_stats.medium += 1,
                "low" => new_stats.low += 1,
                _ => {}
            }
            new_stats.total += 1;
        }
        new_stats.last_updated = state.stats.last_updated;
        state.stats = new_stats;
    }
}

fn validate_anomaly_params(params: &AnomalyParams) -> Result<(), String> {
    match params.method {
        AnomalyMethod::LocalOutlierFactor => {
            if params.k_neighbors < 1 || params.k_neighbors > 1000 {
                return Err("k_neighbors must be between 1 and 1000".to_string());
            }
            if params.radius.is_some_and(|r| !(r > 0.0 && r <= 1000.0)) {
                return Err("radius must be between 0.0 and 1000.0".to_string());
            }
            if params.threshold <= 0.0 || params.threshold > 10.0 {
                return Err("LOF threshold must be between 0.0 and 10.0".to_string());
            }
        }
        AnomalyMethod::ZScore => {
            if params.feature_data.is_none() {
                return Err("feature_data is required for Z-score anomaly detection".to_string());
            }
            if let Some(ref features) = params.feature_data {
                if features.is_empty() {
                    return Err("feature_data cannot be empty".to_string());
                }
            }
            if params.threshold <= 0.0 || params.threshold > 10.0 {
                return Err("Z-score threshold must be between 0.0 and 10.0".to_string());
            }
        }
    }
    Ok(())
}

/// The reply's anomalies. `node_id` is the graph node id as a plain string.
fn anomalies_from(result: &crate::actors::messages::AnomalyResult) -> Vec<Anomaly> {
    let timestamp = Utc::now().timestamp() as u64;
    let number = |v: f32| serde_json::Value::Number(safe_json_number(f64::from(v)));
    result
        .anomalies
        .iter()
        .map(|found| {
            let score = found.anomaly_score;
            let (r#type, severity, description, metadata) = match result.method {
                AnomalyDetectionMethod::ZScore => {
                    let severity = determine_severity_from_zscore(score.abs());
                    (
                        "statistical_outlier",
                        severity,
                        format!(
                            "Statistical outlier with {severity} significance (Z-score: {score:.3})"
                        ),
                        serde_json::json!({
                            "zscore": number(score),
                            "abs_zscore": number(score.abs()),
                        }),
                    )
                }
                _ => {
                    let severity = determine_severity_from_lof_score(score);
                    (
                        "local_outlier",
                        severity,
                        format!(
                            "Node lies in a sparser part of the layout than its neighbours \
                             (LOF score: {score:.3})"
                        ),
                        serde_json::json!({ "lof_score": number(score) }),
                    )
                }
            };
            Anomaly {
                id: Uuid::new_v4().to_string(),
                node_id: found.node_id.to_string(),
                r#type: r#type.to_string(),
                severity: severity.to_string(),
                score: score.abs(),
                description,
                timestamp,
                metadata: Some(metadata),
            }
        })
        .collect()
}

fn determine_severity_from_lof_score(score: f32) -> &'static str {
    if score > 3.0 {
        "critical"
    } else if score > 2.5 {
        "high"
    } else if score > 2.0 {
        "medium"
    } else {
        "low"
    }
}

fn determine_severity_from_zscore(abs_score: f32) -> &'static str {
    if abs_score > 4.0 {
        "critical"
    } else if abs_score > 3.0 {
        "high"
    } else if abs_score > 2.5 {
        "medium"
    } else {
        "low"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actors::gpu::anomaly_detection_actor::AnomalyNode;
    use crate::actors::messages::{AnomalyDetectionStats, AnomalyResult};

    #[test]
    fn a_request_without_a_radius_is_valid_and_a_bad_one_is_refused() {
        let with = |radius| AnomalyParams {
            method: AnomalyMethod::LocalOutlierFactor,
            k_neighbors: 20,
            radius,
            feature_data: None,
            threshold: 1.5,
        };
        assert!(validate_anomaly_params(&with(None)).is_ok());
        assert!(validate_anomaly_params(&with(Some(50.0))).is_ok());
        for bad in [0.0, -1.0, 1000.1, f32::NAN] {
            assert!(validate_anomaly_params(&with(Some(bad))).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_reply_carries_plain_graph_node_ids() {
        for (method, score) in [
            (AnomalyDetectionMethod::LOF, 2.6),
            (AnomalyDetectionMethod::ZScore, -2.6),
        ] {
            let result = AnomalyResult {
                lof_scores: None,
                local_densities: None,
                zscore_values: None,
                anomaly_threshold: 1.5,
                num_anomalies: 1,
                anomalies: vec![AnomalyNode {
                    node_id: 20,
                    anomaly_score: score,
                    reason: String::new(),
                    anomaly_type: String::new(),
                    severity: String::new(),
                    explanation: String::new(),
                    features: vec![],
                }],
                stats: AnomalyDetectionStats {
                    total_nodes_analyzed: 4,
                    anomalies_found: 1,
                    detection_threshold: 1.5,
                    computation_time_ms: 0,
                    method: method.clone(),
                    average_anomaly_score: 2.6,
                    max_anomaly_score: 2.6,
                    min_anomaly_score: 2.6,
                },
                method,
                threshold: 1.5,
            };
            let reply = anomalies_from(&result);
            assert_eq!(reply.len(), 1);
            assert_eq!(reply[0].node_id, "20");
            assert_eq!(reply[0].score, 2.6);
        }
    }
}
