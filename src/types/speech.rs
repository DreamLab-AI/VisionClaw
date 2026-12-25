use serde::{Deserialize, Serialize};
use std::error::Error;
use std::fmt;
use tokio::sync::mpsc;

#[derive(Debug)]
pub enum SpeechError {
    WebSocketError(tungstenite::Error),
    ConnectionError(String),
    SendError(mpsc::error::SendError<SpeechCommand>),
    SerializationError(serde_json::Error),
    ProcessError(std::io::Error),
    Base64Error(base64::DecodeError),
    BroadcastError(String),
    TTSError(String),
}

impl fmt::Display for SpeechError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SpeechError::WebSocketError(e) => write!(f, "WebSocket error: {}", e),
            SpeechError::ConnectionError(msg) => write!(f, "Connection error: {}", msg),
            SpeechError::SendError(e) => write!(f, "Send error: {}", e),
            SpeechError::SerializationError(e) => write!(f, "Serialization error: {}", e),
            SpeechError::ProcessError(e) => write!(f, "Process error: {}", e),
            SpeechError::Base64Error(e) => write!(f, "Base64 error: {}", e),
            SpeechError::BroadcastError(msg) => write!(f, "Broadcast error: {}", msg),
            SpeechError::TTSError(msg) => write!(f, "TTS error: {}", msg),
        }
    }
}

impl Error for SpeechError {}

impl From<tungstenite::Error> for SpeechError {
    fn from(err: tungstenite::Error) -> Self {
        SpeechError::WebSocketError(err)
    }
}

impl From<mpsc::error::SendError<SpeechCommand>> for SpeechError {
    fn from(err: mpsc::error::SendError<SpeechCommand>) -> Self {
        SpeechError::SendError(err)
    }
}

impl From<serde_json::Error> for SpeechError {
    fn from(err: serde_json::Error) -> Self {
        SpeechError::SerializationError(err)
    }
}

impl From<std::io::Error> for SpeechError {
    fn from(err: std::io::Error) -> Self {
        SpeechError::ProcessError(err)
    }
}

impl From<base64::DecodeError> for SpeechError {
    fn from(err: base64::DecodeError) -> Self {
        SpeechError::Base64Error(err)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TTSProvider {
    PocketTts,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum STTProvider {
    Whisper,
    OpenAI,
}

/// The signed-in user behind an utterance, with the access level their role
/// gave them when it was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechCaller {
    pub pubkey: String,
    pub access: crate::utils::auth::AccessLevel,
}

/// A line on the transcript stream. It belongs to one user, and only that
/// user's sockets may be sent it.
#[derive(Debug, Clone)]
pub struct Transcript {
    pub speaker: SpeechCaller,
    pub text: String,
    /// `true` for words the user spoke; `false` for the service's own lines
    /// (readiness, command replies), which must never be read as commands.
    pub spoken: bool,
}

/// A chunk of synthesised speech for one user.
#[derive(Debug, Clone)]
pub struct SpeechAudio {
    /// Pubkey of the user it is for.
    pub listener: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub enum SpeechCommand {
    /// Stop the speech being played to this user.
    StopSpeech {
        listener: String,
    },
    Initialize,
    SendMessage(String),
    /// Speak a text to one user.
    TextToSpeech {
        text: String,
        options: SpeechOptions,
        listener: String,
    },
    Close,
    SetTTSProvider(TTSProvider),
    SetSTTProvider(STTProvider),
    StartTranscription(TranscriptionOptions, SpeechCaller),
    StopTranscription(SpeechCaller),
    ProcessAudioChunk(Vec<u8>, SpeechCaller),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeechOptions {
    /// Empty for the one the operator chose.
    pub voice: String,
    pub speed: f32,
    pub stream: bool,
    /// Output format: "opus" (default), "mp3", "wav"
    #[serde(default = "default_opus_format")]
    pub format: String,
}

fn default_opus_format() -> String {
    "opus".to_string()
}

impl Default for SpeechOptions {
    fn default() -> Self {
        Self {
            voice: String::new(),
            speed: 1.0,
            stream: true,
            format: "opus".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptionOptions {
    pub language: Option<String>,
    pub model: Option<String>,
    pub temperature: Option<f32>,
    pub stream: bool,
}

impl Default for TranscriptionOptions {
    fn default() -> Self {
        Self {
            language: None,
            model: Some("whisper-1".to_string()),
            temperature: None,
            stream: true,
        }
    }
}

/// Audio routing target — where synthesized audio should be delivered
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AudioTarget {
    /// Send to all connected clients (legacy broadcast)
    Broadcast,
    /// Send only to a specific user's WebSocket session
    User(String),
    /// Inject into LiveKit room as spatial audio at a position
    Spatial {
        room: String,
        participant_id: String,
        position: [f32; 3],
    },
    /// Send to specific user AND inject spatially
    UserAndSpatial {
        user_id: String,
        room: String,
        participant_id: String,
        position: [f32; 3],
    },
}
