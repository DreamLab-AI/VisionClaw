//! `/health` of a running server says something about the GPU. Without `VISIONCLAW_URL` there is no
//! server to ask: the probe passes, and its `SKIP:` line shows only with `--show-output`.

use serde_json::Value;
use visionclaw_integration_tests::require_server;

#[tokio::test]
async fn the_health_endpoint_reports_gpu_status() {
    let h = require_server!();

    let response = h.get("/health").await.expect("/health answers");
    assert!(
        response.status().is_success(),
        "/health answered {}",
        response.status()
    );

    let body: Value = response.json().await.expect("/health answers in JSON");

    // The server may report GPU readiness under any of these keys depending on
    // build features; the assertion is that *something* says so, not which.
    let reported = ["gpu", "gpu_enabled", "gpu_status", "cuda", "gpu_available"]
        .iter()
        .any(|key| body.get(*key).is_some());

    assert!(
        reported,
        "/health carries no GPU status field at all: {body}"
    );
}
