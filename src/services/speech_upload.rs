//! One recorded file in, its words out: the upload providers behind a binary
//! frame on `/ws/speech` (Whisper WebUI, or OpenAI where an administrator chose
//! it). Held speech from the headset does not come here (`speech_recogniser`).
//!
//! An error is a sentence for the speaker. What a provider answers may quote what
//! was said, so of a failure only its kind and HTTP status are logged.

use std::time::Duration;

use log::{error, info};
use reqwest::{multipart, Client};
use serde_json::Value;

use crate::config::WhisperSettings;

const DEFAULT_WHISPER: &str = "http://whisper-webui-backend:8000";
/// One request, the upload included.
const REQUEST: Duration = Duration::from_secs(30);
const POLL: Duration = Duration::from_millis(200);
const POLLS: u32 = 30;

const NO_ANSWER: &str = "Your speech could not be transcribed: the service did not answer.";
const REFUSED: &str = "Your speech could not be transcribed: the service refused it.";
const UNUSABLE: &str = "Your speech could not be transcribed: the service gave no usable answer.";
const SLOW: &str = "Your speech could not be transcribed in time.";

fn unreachable(what: &str, e: &reqwest::Error) -> &'static str {
    // The error's own text holds the URL, which may carry a credential.
    let kind = if e.is_timeout() {
        "timed out"
    } else {
        "could not be reached"
    };
    error!("{what} {kind}");
    NO_ANSWER
}

fn refused(what: &str, status: reqwest::StatusCode) -> &'static str {
    error!("{what} answered {status}");
    REFUSED
}

async fn json_of(what: &str, response: reqwest::Response) -> Result<Value, &'static str> {
    if !response.status().is_success() {
        return Err(refused(what, response.status()));
    }
    response.json().await.map_err(|_| {
        error!("{what} did not answer with JSON");
        UNUSABLE
    })
}

fn file_part(
    audio: Vec<u8>,
    name: &'static str,
    mime: &str,
) -> Result<multipart::Part, &'static str> {
    multipart::Part::bytes(audio)
        .file_name(name)
        .mime_str(mime)
        .map_err(|_| UNUSABLE)
}

/// Queue the file with Whisper WebUI and wait for its task to finish.
pub(crate) async fn whisper(
    http: &Client,
    config: &WhisperSettings,
    audio: Vec<u8>,
) -> Result<String, &'static str> {
    const WHAT: &str = "Whisper";
    let base = config
        .api_url
        .as_deref()
        .unwrap_or(DEFAULT_WHISPER)
        .trim_end_matches('/');
    let (mime, name) = if audio.starts_with(b"RIFF") {
        ("audio/wav", "audio.wav")
    } else {
        ("audio/webm", "audio.webm")
    };
    let mut form = multipart::Form::new().part("file", file_part(audio, name, mime)?);
    for (field, value) in [
        ("model_size", config.default_model.clone()),
        ("lang", config.default_language.clone()),
        ("temperature", config.temperature.map(|v| v.to_string())),
        ("vad_filter", config.vad_filter.map(|v| v.to_string())),
        (
            "word_timestamps",
            config.word_timestamps.map(|v| v.to_string()),
        ),
        ("initial_prompt", config.initial_prompt.clone()),
    ] {
        if let Some(value) = value {
            form = form.text(field, value);
        }
    }
    let response = http
        .post(format!("{base}/transcription/"))
        .timeout(REQUEST)
        .multipart(form)
        .send()
        .await
        .map_err(|e| unreachable(WHAT, &e))?;
    let queued = json_of(WHAT, response).await?;
    let Some(id) = queued.get("identifier").and_then(Value::as_str) else {
        error!("Whisper queued the file without an identifier");
        return Err(UNUSABLE);
    };

    for _ in 0..POLLS {
        tokio::time::sleep(POLL).await;
        let response = http
            .get(format!("{base}/task/{id}"))
            .timeout(REQUEST)
            .send()
            .await
            .map_err(|e| unreachable(WHAT, &e))?;
        // A task may not be listed at once, so a refusal here is asked again.
        if !response.status().is_success() {
            continue;
        }
        let task = json_of(WHAT, response).await?;
        match task.get("status").and_then(Value::as_str) {
            Some("completed") => {
                let Some(segments) = task.get("result").and_then(Value::as_array) else {
                    error!("Whisper completed the task without a result");
                    return Err(UNUSABLE);
                };
                let text: Vec<&str> = segments
                    .iter()
                    .filter_map(|s| s.get("text")?.as_str())
                    .collect();
                let text = text.join(" ").trim().to_string();
                info!(
                    "Whisper transcription of {} characters",
                    text.chars().count()
                );
                return Ok(text);
            }
            Some("failed") => {
                error!("Whisper reported the task as failed");
                return Err(UNUSABLE);
            }
            _ => {}
        }
    }
    error!("Whisper did not finish the task in time");
    Err(SLOW)
}

/// OpenAI's transcription, used only where an administrator selected it and gave a key.
pub(crate) async fn openai(
    http: &Client,
    api_key: &str,
    audio: Vec<u8>,
) -> Result<String, &'static str> {
    const WHAT: &str = "OpenAI transcription";
    let form = multipart::Form::new()
        .part("file", file_part(audio, "audio.wav", "audio/wav")?)
        .text("model", "whisper-1")
        .text("response_format", "json");
    let response = http
        .post("https://api.openai.com/v1/audio/transcriptions")
        .timeout(REQUEST)
        .bearer_auth(api_key)
        .multipart(form)
        .send()
        .await
        .map_err(|e| unreachable(WHAT, &e))?;
    let answer = json_of(WHAT, response).await?;
    match answer.get("text").and_then(Value::as_str) {
        Some(text) => Ok(text.trim().to_string()),
        None => {
            error!("{WHAT} answered without a text");
            Err(UNUSABLE)
        }
    }
}
