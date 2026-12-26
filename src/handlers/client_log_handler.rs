use actix_web::{web, HttpRequest, HttpResponse};
use chrono::Local;
use log::{debug, error, info, warn};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use uuid::Uuid;

use crate::middleware::auth::get_authenticated_user;
use crate::ok_json;
use crate::telemetry::agent_telemetry::{get_telemetry_logger, CorrelationId};
use crate::utils::log_filter::unnamed;
use crate::utils::validation::rate_limit::{RateLimitConfig, RateLimiter};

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

/// Bytes kept of a short field (a name, an address), and of a long one (a
/// message, data, a stack trace).
const MAX_NAME: usize = 1024;
const MAX_TEXT: usize = 4096;

const LOG_FILE: &str = "/app/logs/client.log";

/// Lines one user may add in a burst, and how many they regain a minute. The
/// web client sends at most 50 at a time, about once a second.
static LINES: Lazy<RateLimiter> = Lazy::new(|| {
    RateLimiter::new(RateLimitConfig {
        requests_per_minute: 600,
        burst_size: 1000,
        // Over the limit, lines are dropped; nobody is banned.
        max_violations: u32::MAX,
        ..Default::default()
    })
});

/// Client text, fit for one log line: line ends, terminal codes and characters
/// that reorder text become spaces, and at most `max` bytes are kept.
fn clean(text: &str, max: usize) -> String {
    let mut out = String::with_capacity(text.len().min(max));
    for c in text.chars() {
        let c = match c {
            '\u{2028}' | '\u{2029}' | '\u{200e}' | '\u{200f}' => ' ',
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        };
        if out.len() + c.len_utf8() > max {
            out.push('…');
            break;
        }
        out.push(c);
    }
    out
}

/// The lines `user`'s entry adds to `client.log`, each with its newline. The
/// user is the verified one; everything after is what the client said.
fn file_lines(
    entry: &LogEntry,
    user: &str,
    session: &str,
    correlation: &Uuid,
    timestamp: &str,
) -> Vec<String> {
    let session = clean(session, MAX_NAME);
    let optional = |text: &Option<String>| match text {
        Some(text) => clean(text, MAX_NAME),
        None => "unknown".to_string(),
    };
    let data = match &entry.data {
        Some(data) => format!(" | Data: {}", clean(&data.to_string(), MAX_TEXT)),
        None => String::new(),
    };
    let mut lines = vec![format!(
        "[{timestamp}] [user:{user}] [{}] [{}] [corr:{correlation}] {session} - {} | UA: {} | URL: {}{data}\n",
        clean(&entry.level, 16).to_uppercase(),
        clean(&entry.namespace, MAX_NAME),
        clean(&entry.message, MAX_TEXT),
        optional(&entry.user_agent),
        optional(&entry.url),
    )];
    if let Some(stack) = &entry.stack {
        lines.push(format!(
            "[{timestamp}] [user:{user}] [STACK] [corr:{correlation}] {session} {}\n",
            clean(stack, MAX_TEXT)
        ));
    }
    lines
}

/// The line `user`'s entry adds to the server log.
fn server_line(entry: &LogEntry, user: &str, correlation: &Uuid) -> String {
    format!(
        "[CLIENT:{correlation}] [user:{user}] {} - {}",
        clean(&entry.namespace, MAX_NAME),
        clean(&entry.message, MAX_TEXT)
    )
}

/// Append `user`'s entries to the file at `path` and to the server log, up to
/// the user's allowance. Returns how many entries were written.
fn write_entries(
    path: &Path,
    user: &str,
    logs: &[LogEntry],
    session: &str,
    correlation: &Uuid,
) -> std::io::Result<usize> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    let mut written = 0;
    for entry in logs {
        if !LINES.is_allowed(user) {
            break;
        }
        let timestamp = Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string();
        for line in file_lines(entry, user, session, correlation, &timestamp) {
            file.write_all(unnamed(&line).as_bytes())?;
        }
        let line = server_line(entry, user, correlation);
        match entry.level.as_str() {
            "error" => error!("{line}"),
            "warn" => warn!("{line}"),
            "info" => info!("{line}"),
            _ => debug!("{line}"),
        }
        written += 1;
    }
    file.flush()?;
    Ok(written)
}

pub async fn handle_client_logs(
    req: HttpRequest,
    payload: web::Json<ClientLogsPayload>,
) -> Result<HttpResponse, actix_web::Error> {
    // The RBAC gate has verified the caller and left the identity here.
    let Some(user) = get_authenticated_user(&req) else {
        return Ok(HttpResponse::Unauthorized().body("Authentication required"));
    };

    // SECURITY: Reject oversized payloads to prevent DoS
    if payload.logs.len() > MAX_LOG_ENTRIES {
        warn!(
            "Client log payload rejected: {} entries exceeds limit of {}",
            payload.logs.len(),
            MAX_LOG_ENTRIES
        );
        return Ok(HttpResponse::PayloadTooLarge().json(serde_json::json!({
            "status": "error",
            "message": format!("Too many log entries: {} exceeds maximum of {}", payload.logs.len(), MAX_LOG_ENTRIES)
        })));
    }

    let header_session_id = req
        .headers()
        .get("X-Session-ID")
        .and_then(|h| h.to_str().ok())
        .map(|s| s.to_string());

    let client_session_id = clean(
        header_session_id.as_ref().unwrap_or(&payload.session_id),
        MAX_NAME,
    );

    let correlation_id = Uuid::parse_str(&client_session_id).unwrap_or_else(|_| {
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
        .with_client_session_id(&client_session_id)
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

    let written = write_entries(
        Path::new(LOG_FILE),
        &user.pubkey,
        &payload.logs,
        &client_session_id,
        &correlation_id,
    )
    .map_err(|e| {
        error!("Failed to write client.log: {}", e);
        actix_web::error::ErrorInternalServerError("Failed to write the log")
    })?;
    if written == 0 && !payload.logs.is_empty() {
        return Ok(HttpResponse::TooManyRequests().json(serde_json::json!({
            "status": "error",
            "message": "Too many log lines. Try again in a minute."
        })));
    }

    debug!(
        "Received {} log entries from client session {} (correlation: {})",
        payload.logs.len(),
        client_session_id,
        correlation_id
    );

    ok_json!(serde_json::json!({
        "status": "success",
        "received": payload.logs.len(),
        "written": written,
        "correlation_id": correlation_id.to_string(),
        "session_id": client_session_id
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{test, App};

    fn entry(message: &str) -> LogEntry {
        serde_json::from_value(serde_json::json!({
            "level": "error", "namespace": "ui", "message": message, "timestamp": "t",
        }))
        .unwrap()
    }

    fn all_lines(entry: &LogEntry, session: &str) -> Vec<String> {
        let mut lines = file_lines(entry, "u", session, &Uuid::nil(), "now");
        lines.push(server_line(entry, "u", &Uuid::nil()) + "\n");
        lines
    }

    /// The file is written beside the server's log, so the filter of that does not reach it.
    #[::core::prelude::v1::test]
    fn the_file_does_not_name_the_class_of_a_case() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("client.log");
        let mut e = entry("opened vc-elev-qzplan");
        e.url = Some("http://host/cases/vc-elev-qzplan/history".into());
        e.data = Some(serde_json::json!({ "case_id": "vc-elev-qzplan--2" }));
        e.stack = Some("at vc-elev-qzplan".into());
        assert_eq!(
            write_entries(&path, "names", &[e], "s", &Uuid::nil()).unwrap(),
            1
        );
        let file = std::fs::read_to_string(&path).unwrap();
        assert!(!file.contains("qzplan"), "{file}");
        assert_eq!(file.matches("vc-elev-#").count(), 4, "{file}");
        assert!(file.contains("/history"), "{file}");
    }

    #[::core::prelude::v1::test]
    fn an_entry_cannot_add_a_line_or_a_terminal_code() {
        // Line ends, an escape sequence, C1, Unicode line ends, bidi controls.
        let bad =
            "a\r\n[now] [ERROR] forged\u{1b}[2J\u{85}\u{9b}\u{2028}\u{2029}\u{202e}\u{2066}b\0";
        let mut e = entry(bad);
        e.level = bad.into();
        e.namespace = bad.into();
        e.user_agent = Some(bad.into());
        e.url = Some(bad.into());
        e.stack = Some(bad.into());
        e.data = Some(serde_json::json!({ "k": bad }));
        for line in all_lines(&e, bad) {
            let text = line.strip_suffix('\n').expect("ends its line");
            let odd: Vec<char> = text
                .chars()
                .filter(|c| c.is_control() || "\u{2028}\u{2029}\u{202e}\u{2066}".contains(*c))
                .collect();
            assert!(odd.is_empty(), "{odd:?} in {text:?}");
            assert!(text.contains('b'), "the rest is kept: {text:?}");
        }
    }

    #[::core::prelude::v1::test]
    fn a_line_has_a_longest_length() {
        let long = "\u{e9}".repeat(100_000);
        let mut e = entry(&long);
        e.level = long.clone();
        e.namespace = long.clone();
        e.user_agent = Some(long.clone());
        e.url = Some(long.clone());
        e.stack = Some(long.clone());
        e.data = Some(serde_json::json!({ "k": long }));
        for line in all_lines(&e, &long) {
            assert!(line.len() <= 16 * 1024, "{} bytes", line.len());
        }
        let line = server_line(&entry("short"), "u", &Uuid::nil());
        assert!(line.ends_with("[user:u] ui - short"), "{line}");
    }

    #[actix_web::test]
    async fn a_user_adds_only_so_many_lines_and_another_user_still_may() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("client.log");
        let logs: Vec<LogEntry> = (0..1100).map(|_| entry("m")).collect();
        let write = |user: &str, n: usize| {
            write_entries(&path, user, &logs[..n], "s", &Uuid::nil()).unwrap()
        };
        let first = write("log-test-one", 1100);
        assert!((1000..1100).contains(&first), "{first}");
        assert!(write("log-test-one", 1100) < 100);
        assert_eq!(write("log-test-two", 5), 5);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.lines().count() < 1105 + 100);
    }

    #[actix_web::test]
    async fn every_line_names_the_verified_user() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("client.log");
        let mut e = entry("m");
        e.stack = Some("at x".into());
        write_entries(&path, "log-test-named", &[e], "s", &Uuid::nil()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 2);
        for line in text.lines() {
            assert!(line.contains("[user:log-test-named]"), "{line}");
        }
    }

    #[actix_web::test]
    async fn an_unsigned_batch_is_refused() {
        let app = test::init_service(
            App::new().route("/client-logs", web::post().to(handle_client_logs)),
        )
        .await;
        let r = test::TestRequest::post()
            .uri("/client-logs")
            .set_json(serde_json::json!({"logs": [], "sessionId": "s", "timestamp": "t"}));
        let r = test::call_service(&app, r.to_request()).await;
        assert_eq!(r.status(), 401);
    }
}
