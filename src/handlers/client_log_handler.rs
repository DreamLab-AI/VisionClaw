use actix_web::{web, HttpRequest, HttpResponse};
use chrono::Local;
use log::{debug, error, info};
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write;
use uuid::Uuid;

use crate::ok_json;
use crate::telemetry::agent_telemetry::{get_telemetry_logger, CorrelationId};
use crate::AppState;

#[derive(Debug, Deserialize, Serialize)]
pub struct LogEntry {
    level: String,
    namespace: String,
    message: String,
    timestamp: String,
    data: Option<serde_json::Value>,
    #[serde(rename = "userAgent")]
    user_agent: Option<String>,
    url: Option<String>,
    stack: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct ClientLogsPayload {
    logs: Vec<LogEntry>,
    #[serde(rename = "sessionId")]
    session_id: String,
    // Required by the payload contract: a batch without it is rejected (400).
    #[allow(dead_code)]
    timestamp: String,
}

/// Maximum number of log entries accepted per request to prevent DoS
const MAX_LOG_ENTRIES: usize = 1000;

/// The lines an entry adds to `client.log`, each with its newline.
fn file_lines(entry: &LogEntry, session: &str, correlation: &Uuid, timestamp: &str) -> Vec<String> {
    let unknown = "unknown".to_string();
    let data = match &entry.data {
        Some(data) => format!(
            " | Data: {}",
            serde_json::to_string(data).unwrap_or_default()
        ),
        None => String::new(),
    };
    let mut lines = vec![format!(
        "[{timestamp}] [{}] [{}] [corr:{correlation}] {session} - {} | UA: {} | URL: {}{data}\n",
        entry.level.to_uppercase(),
        entry.namespace,
        entry.message,
        entry.user_agent.as_ref().unwrap_or(&unknown),
        entry.url.as_ref().unwrap_or(&unknown),
    )];
    if let Some(stack) = &entry.stack {
        lines.push(format!(
            "[{timestamp}] [STACK] [corr:{correlation}] {session}\n{stack}\n"
        ));
    }
    lines
}

/// The line an entry adds to the server log.
fn server_line(entry: &LogEntry, correlation: &Uuid) -> String {
    format!(
        "[CLIENT:{correlation}] {} - {}",
        entry.namespace, entry.message
    )
}

pub async fn handle_client_logs(
    req: HttpRequest,
    payload: web::Json<ClientLogsPayload>,
    _app_state: web::Data<AppState>,
) -> Result<HttpResponse, actix_web::Error> {
    // SECURITY: Reject oversized payloads to prevent DoS
    if payload.logs.len() > MAX_LOG_ENTRIES {
        log::warn!(
            "Client log payload rejected: {} entries exceeds limit of {}",
            payload.logs.len(),
            MAX_LOG_ENTRIES
        );
        return Ok(HttpResponse::PayloadTooLarge().json(serde_json::json!({
            "status": "error",
            "message": format!("Too many log entries: {} exceeds maximum of {}", payload.logs.len(), MAX_LOG_ENTRIES)
        })));
    }

    let log_file_path = "/app/logs/client.log";

    let header_session_id = req
        .headers()
        .get("X-Session-ID")
        .and_then(|h| h.to_str().ok())
        .map(|s| s.to_string());

    let client_session_id = header_session_id.as_ref().unwrap_or(&payload.session_id);

    let correlation_id = Uuid::parse_str(client_session_id).unwrap_or_else(|_| {
        let new_corr_id = Uuid::new_v4();
        debug!(
            "Created new correlation ID for session {}: {}",
            client_session_id, new_corr_id
        );
        new_corr_id
    });

    if let Some(telemetry) = get_telemetry_logger() {
        let event = crate::telemetry::agent_telemetry::TelemetryEvent::new(
            CorrelationId(correlation_id.to_string()),
            crate::telemetry::agent_telemetry::LogLevel::INFO,
            "client_logs",
            "logs_received",
            &format!(
                "Received {} log entries from client session",
                payload.logs.len()
            ),
            "client_log_handler",
        )
        .with_client_session_id(client_session_id)
        .with_metadata("log_count", serde_json::json!(payload.logs.len()))
        .with_metadata(
            "has_x_session_id_header",
            serde_json::json!(header_session_id.is_some()),
        )
        .with_metadata(
            "correlation_id",
            serde_json::json!(correlation_id.to_string()),
        );

        telemetry.log_event(event);
    }

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_file_path)
        .map_err(|e| {
            error!("Failed to open client.log: {}", e);
            actix_web::error::ErrorInternalServerError(format!("Failed to open log file: {}", e))
        })?;

    for entry in &payload.logs {
        let timestamp = Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string();
        for line in file_lines(entry, &payload.session_id, &correlation_id, &timestamp) {
            file.write_all(line.as_bytes()).map_err(|e| {
                error!("Failed to write to client.log: {}", e);
                actix_web::error::ErrorInternalServerError(format!("Failed to write log: {}", e))
            })?;
        }
        let line = server_line(entry, &correlation_id);
        match entry.level.as_str() {
            "error" => error!("{line}"),
            "warn" => log::warn!("{line}"),
            "info" => info!("{line}"),
            _ => debug!("{line}"),
        }
    }

    file.flush().map_err(|e| {
        error!("Failed to flush client.log: {}", e);
        actix_web::error::ErrorInternalServerError(format!("Failed to flush log file: {}", e))
    })?;

    debug!(
        "Received {} log entries from client session {} (correlation: {})",
        payload.logs.len(),
        payload.session_id,
        correlation_id
    );

    ok_json!(serde_json::json!({
        "status": "success",
        "received": payload.logs.len(),
        "correlation_id": correlation_id.to_string(),
        "session_id": client_session_id
    }))
}
