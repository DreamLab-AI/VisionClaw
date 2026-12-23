// src/handlers/kpi_handler.rs
//! HTTP surface for the REC-4 four-KPI dashboard (ADR-043 resurrection,
//! ADR-130 Decision 5).
//!
//! Two routes, mounted under `/api`:
//!   * `GET /api/kpi/summary` — the four-tile summary. At most once per
//!     `SNAPSHOT_INTERVAL_MS` a call computes the live KPIs from source events,
//!     persists a snapshot with lineage for each and fires `CANARY-VC-REC4-KPI`;
//!     calls in between get that summary again (`computed_at_ms` says when). A
//!     KPI with no source yet returns `status: "awaiting_data_source"` and the
//!     named source — never a value.
//!   * `GET /api/kpi/lineage/{snapshot_id}` — the `DERIVED_FROM` trail for a
//!     persisted snapshot: the source events a KPI value was computed from
//!     (WP-8 AC3). Power user.
//!
//! The compute + persist happens on read so the stored series always traces to
//! the events that produced it. The interval keeps reads, which may be
//! anonymous, from growing the database.

use actix_web::{web, HttpResponse, Result};

use crate::middleware::RequireAuth;
use crate::ok_json;
use crate::services::kpi_compute::KpiComputeService;

/// `GET /api/kpi/summary`
pub async fn summary(service: web::Data<KpiComputeService>) -> Result<HttpResponse> {
    match service.current_summary().await {
        Ok(summary) => ok_json!(summary),
        Err(e) => Ok(HttpResponse::InternalServerError().json(serde_json::json!({ "error": e }))),
    }
}

/// `GET /api/kpi/lineage/{snapshot_id}`
pub async fn lineage(
    service: web::Data<KpiComputeService>,
    path: web::Path<i64>,
) -> Result<HttpResponse> {
    let snapshot_id = path.into_inner();
    match service.lineage_for(snapshot_id).await {
        Ok(rows) => ok_json!(serde_json::json!({
            "snapshot_id": snapshot_id,
            "lineage": rows,
        })),
        Err(e) => Ok(HttpResponse::InternalServerError().json(serde_json::json!({ "error": e }))),
    }
}

pub fn configure_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/kpi")
            .route("/summary", web::get().to(summary))
            // The summary is aggregate figures. The lineage names cases and
            // decisions, so it needs a power user even when reads are public.
            .service(
                web::resource("/lineage/{snapshot_id}")
                    .wrap(RequireAuth::power_user())
                    .route(web::get().to(lineage)),
            ),
    );
}
