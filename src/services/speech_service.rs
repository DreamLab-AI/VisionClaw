use crate::config::AppFullSettings;
use crate::time;
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;
use tokio::sync::{mpsc, oneshot, Mutex, RwLock};
use tokio::task;
use tokio_tungstenite::{connect_async, tungstenite, MaybeTlsStream, WebSocketStream};
use tungstenite::http::Request;
// use crate::config::Settings;
use crate::actors::voice_commands::{SwarmIntent, VoiceCommand};
use crate::errors::{SpeechError as VisionSpeechError, VisionClawError, VisionClawResult};
use crate::services::integration_config::{
    process_env, speech_recogniser_url, speech_voice, SpeechVoice,
};
use crate::services::speech_recogniser::{Patience, Recogniser};
use crate::services::speech_upload;
use crate::services::spoken_reply::{self, Silent, MAX_REPLY_TIME};
use crate::types::speech::{
    STTProvider, SpeechAudio, SpeechCaller, SpeechCommand, SpeechOptions, TTSProvider, Transcript,
    TranscriptionOptions,
};
use crate::utils::auth::AccessLevel;
use crate::utils::mcp_connection::{
    call_agent_list, call_agent_spawn, call_swarm_init, call_task_orchestrate,
};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use futures::{SinkExt, StreamExt};
use log::{debug, error, info};
use tokio::net::TcpStream;
use url::Url;
// DEPRECATED: call_task_orchestrate_docker removed - use TaskOrchestratorActor
use crate::services::voice_authority::{authorise, VoiceAction};
use crate::services::voice_context_manager::VoiceContextManager;
use chrono;
use reqwest::Client;
use uuid::Uuid;

/// What a log line may say about a spoken command: its kind, and for a task how
/// long it is. What people say is not written to the log.
pub(crate) fn describe_intent(intent: &SwarmIntent) -> String {
    match intent {
        SwarmIntent::SpawnAgent { .. } => "spawn agent".to_string(),
        SwarmIntent::QueryStatus { .. } => "query status".to_string(),
        SwarmIntent::ExecuteTask { description, .. } => {
            format!("task of {} characters", description.chars().count())
        }
        SwarmIntent::UpdateGraph { .. } => "update graph".to_string(),
        SwarmIntent::ListAgents => "list agents".to_string(),
        SwarmIntent::StopAgent { .. } => "stop agent".to_string(),
        SwarmIntent::Help => "help".to_string(),
    }
}

/// Recordings one user may have waiting to be transcribed.
const MAX_UPLOADS: usize = 4;

/// One user's recordings under way: how many, and the last of them.
struct Uploads {
    waiting: Arc<AtomicUsize>,
    last: task::JoinHandle<()>,
}

/// One listener's speech being fetched and played. Dropping it stops it.
struct Playback {
    task: task::JoinHandle<()>,
    /// Resolves once the speech service has answered, or the task is over.
    begun: oneshot::Receiver<()>,
}

impl Playback {
    /// Stop it, and return once it sends nothing more.
    async fn stop(mut self) {
        self.task.abort();
        let _ = (&mut self.task).await;
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub struct SpeechService {
    sender: Arc<Mutex<mpsc::Sender<SpeechCommand>>>,

    settings: Arc<RwLock<AppFullSettings>>,

    tts_provider: Arc<RwLock<TTSProvider>>,

    stt_provider: Arc<RwLock<STTProvider>>,

    audio_tx: broadcast::Sender<SpeechAudio>,

    transcription_tx: broadcast::Sender<Transcript>,

    http_client: Arc<Client>,

    context_manager: Arc<VoiceContextManager>,

    recogniser: Recogniser,
}

/// The client for the speech services. None may hold a request for ever: a stream may be
/// long, but not silent for half a minute. What people say or have said to them goes only to
/// the address the operator set, so a redirect is an answer that cannot be used, and a proxy
/// named in the environment is not asked.
fn speech_client() -> Client {
    Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        // The default client would follow redirects, and fails for the same reason.
        .expect("the TLS library is there")
}

impl SpeechService {
    pub fn new(settings: Arc<RwLock<AppFullSettings>>) -> Self {
        let (tx, rx) = mpsc::channel(100);
        let sender = Arc::new(Mutex::new(tx));

        let (audio_tx, _) = broadcast::channel(100);

        let http_client = Arc::new(speech_client());

        let (transcription_tx, _) = broadcast::channel(100);

        let service = SpeechService {
            sender,
            settings,
            tts_provider: Arc::new(RwLock::new(TTSProvider::PocketTts)),
            stt_provider: Arc::new(RwLock::new(STTProvider::Whisper)),
            audio_tx,
            transcription_tx,
            http_client,
            context_manager: Arc::new(VoiceContextManager::new()),
            recogniser: Recogniser::new(speech_recogniser_url(process_env), Patience::default()),
        };

        service.start(rx);

        service
    }

    fn start(&self, mut receiver: mpsc::Receiver<SpeechCommand>) {
        let settings: Arc<RwLock<AppFullSettings>> = Arc::clone(&self.settings);
        let http_client = Arc::clone(&self.http_client);
        let tts_provider = Arc::clone(&self.tts_provider);
        let stt_provider = Arc::clone(&self.stt_provider);
        let audio_tx = self.audio_tx.clone();
        let transcription_tx = self.transcription_tx.clone();

        task::spawn(async move {
            let mut ws_stream: Option<WebSocketStream<MaybeTlsStream<TcpStream>>> = None;
            // One playback per listener, so one user's request never cuts off
            // another's.
            let mut tts_tasks: HashMap<String, Playback> = HashMap::new();
            let mut uploads: HashMap<String, Uploads> = HashMap::new();

            while let Some(command) = receiver.recv().await {
                match command {
                    SpeechCommand::Initialize => {
                        let settings_read = settings.read().await;

                        let openai_api_key = match settings_read
                            .openai
                            .as_ref()
                            .and_then(|o| o.api_key.as_ref())
                        {
                            Some(key) if !key.is_empty() => key.clone(),
                            _ => {
                                error!("OpenAI API key not configured or empty. Cannot initialize OpenAI Realtime API.");
                                continue;
                            }
                        };

                        let url_str = "wss://api.openai.com/v1/realtime?model=gpt-4o-realtime-preview-2024-10-01";
                        let url = match Url::parse(url_str) {
                            Ok(url) => url,
                            Err(e) => {
                                error!("Failed to parse OpenAI URL '{}': {}", url_str, e);
                                continue;
                            }
                        };

                        let request = match Request::builder()
                            .uri(url.as_str())
                            .header("Authorization", format!("Bearer {}", openai_api_key))
                            .header("OpenAI-Beta", "realtime=v1")
                            .header("Content-Type", "application/json")
                            .header("User-Agent", "WebXR Graph")
                            .header("Sec-WebSocket-Version", "13")
                            .header(
                                "Sec-WebSocket-Key",
                                tungstenite::handshake::client::generate_key(),
                            )
                            .header("Connection", "Upgrade")
                            .header("Upgrade", "websocket")
                            .body(())
                        {
                            Ok(req) => req,
                            Err(e) => {
                                error!("Failed to build request: {}", e);
                                continue;
                            }
                        };

                        match connect_async(request).await {
                            Ok((mut stream, _)) => {
                                info!("Connected to OpenAI Realtime API");

                                let init_event = json!({
                                    "type": "response.create",
                                    "response": {
                                        "modalities": ["text", "audio"],
                                        "instructions": "You are a helpful AI assistant. Respond naturally and conversationally."
                                    }
                                });

                                if let Err(e) = stream
                                    .send(tungstenite::Message::Text(init_event.to_string()))
                                    .await
                                {
                                    error!("Failed to send initial response.create event: {}", e);
                                    continue;
                                }

                                ws_stream = Some(stream);
                            }
                            Err(e) => error!("Failed to connect to OpenAI Realtime API: {}", e),
                        }
                    }
                    SpeechCommand::SendMessage(msg) => {
                        if let Some(stream) = &mut ws_stream {
                            let msg_event = json!({
                                "type": "conversation.item.create",
                                "item": {
                                    "type": "message",
                                    "role": "user",
                                    "content": [{
                                        "type": "input_text",
                                        "text": msg
                                    }]
                                }
                            });

                            if let Err(e) = stream
                                .send(tungstenite::Message::Text(msg_event.to_string()))
                                .await
                            {
                                error!("Failed to send message to OpenAI: {}", e);
                                continue;
                            }

                            let response_event = json!({
                                "type": "response.create"
                            });

                            if let Err(e) = stream
                                .send(tungstenite::Message::Text(response_event.to_string()))
                                .await
                            {
                                error!("Failed to request response from OpenAI: {}", e);
                                continue;
                            }

                            while let Some(message) = stream.next().await {
                                match message {
                                    Ok(tungstenite::Message::Text(text)) => {
                                        let event = match serde_json::from_str::<serde_json::Value>(
                                            &text,
                                        ) {
                                            Ok(event) => event,
                                            Err(e) => {
                                                error!("Failed to parse server event: {}", e);
                                                continue;
                                            }
                                        };

                                        match event["type"].as_str() {
                                            Some("conversation.item.created") => {
                                                if let Some(content) =
                                                    event["item"]["content"].as_array()
                                                {
                                                    for item in content {
                                                        if item["type"] == "audio" {
                                                            if let Some(audio_data) =
                                                                item["audio"].as_str()
                                                            {
                                                                match BASE64.decode(audio_data) {
                                                                    Ok(audio_bytes) => {
                                                                        debug!("Received audio data of size: {}", audio_bytes.len());
                                                                    },
                                                                    Err(e) => error!("Failed to decode audio data: {}", e),
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            Some("error") => {
                                                error!("OpenAI Realtime API error: {:?}", event);
                                                break;
                                            }
                                            Some("response.completed") => break,
                                            _ => {}
                                        }
                                    }
                                    Ok(tungstenite::Message::Close(_)) => break,
                                    Err(e) => {
                                        error!("Error receiving from OpenAI: {}", e);
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                        } else {
                            error!("OpenAI WebSocket not initialized");
                        }
                    }
                    SpeechCommand::StopSpeech { listener } => {
                        if let Some(playback) = tts_tasks.remove(&listener) {
                            playback.stop().await;
                        }
                    }
                    SpeechCommand::Close => {
                        for (_, playback) in tts_tasks.drain() {
                            playback.stop().await;
                        }
                        if let Some(mut stream) = ws_stream.take() {
                            if let Err(e) = stream.send(tungstenite::Message::Close(None)).await {
                                error!("Failed to send close frame: {}", e);
                            }
                        }
                        break;
                    }
                    SpeechCommand::SetTTSProvider(provider) => {
                        let mut current_provider = tts_provider.write().await;
                        *current_provider = provider.clone();
                        info!("TTS provider updated to: {:?}", provider);
                    }
                    SpeechCommand::TextToSpeech {
                        text,
                        options,
                        listener,
                    } => {
                        tts_tasks.retain(|_, playback| !playback.task.is_finished());
                        let before = tts_tasks.remove(&listener);
                        let provider = tts_provider.read().await.clone();

                        match provider {
                            TTSProvider::PocketTts => {
                                info!("Processing TextToSpeech command with PocketTts provider");
                                let service = speech_voice(
                                    process_env,
                                    settings.read().await.pocket_tts.as_ref(),
                                );
                                let base = service
                                    .url
                                    .unwrap_or_else(|| "http://pocket-tts:8000".to_string());
                                let voice = if options.voice.is_empty() {
                                    service.voice
                                } else {
                                    options.voice
                                };
                                let request = http_client
                                    .post(format!("{base}/v1/audio/speech"))
                                    .json(&json!({
                                        "model": "pocket-tts",
                                        "input": text,
                                        "voice": voice,
                                        "response_format": "pcm",
                                        "speed": 1.0,
                                        "stream": true
                                    }));
                                let audio_tx = audio_tx.clone();
                                let transcripts = transcription_tx.clone();
                                let owner = listener.clone();
                                let (answered, begun) = oneshot::channel();
                                // The request too: a service that hangs holds up only
                                // the listener who asked.
                                let task = tokio::spawn(async move {
                                    // It takes the place of the one before, which has at
                                    // least been asked for by then.
                                    if let Some(mut before) = before {
                                        let _ = (&mut before.begun).await;
                                        before.stop().await;
                                    }
                                    if let Err(why) =
                                        Self::play(request, &owner, audio_tx, answered).await
                                    {
                                        // Nothing acts on a notice, so it carries no authority.
                                        let to = SpeechCaller {
                                            pubkey: owner,
                                            access: AccessLevel::ReadOnly,
                                        };
                                        let _ = transcripts.send(Self::notice(&to, why));
                                    }
                                });
                                tts_tasks.insert(listener, Playback { task, begun });
                            }
                        }
                    }
                    SpeechCommand::SetSTTProvider(provider) => {
                        let mut current_provider = stt_provider.write().await;
                        *current_provider = provider.clone();
                        info!("STT provider updated to: {:?}", provider);
                    }
                    SpeechCommand::StartTranscription(options, caller) => {
                        let notice = |text: &str| Self::notice(&caller, text);
                        let provider = stt_provider.read().await.clone();

                        match provider {
                            STTProvider::Whisper => {
                                info!("Starting Whisper transcription with options: {:?}", options);

                                let whisper_config = {
                                    let s = settings.read().await;
                                    s.whisper.clone()
                                };

                                if let Some(config) = whisper_config {
                                    let api_url = config
                                        .api_url
                                        .as_deref()
                                        .unwrap_or("http://whisper-webui-backend:8000");
                                    info!("Whisper STT initialized with API URL: {}", api_url);

                                    let _ = transcription_tx.send(notice("Whisper STT ready"));
                                } else {
                                    error!("Whisper configuration not found");
                                    let _ = transcription_tx
                                        .send(notice("Whisper STT configuration missing"));
                                }
                            }
                            STTProvider::OpenAI => {
                                info!("Starting OpenAI transcription with options: {:?}", options);
                                let openai_config = {
                                    let s = settings.read().await;
                                    s.openai.clone()
                                };

                                if let Some(config) = openai_config {
                                    if config.api_key.is_some() {
                                        info!("OpenAI STT initialized with API key configured");
                                        let _ = transcription_tx.send(notice("OpenAI STT ready"));
                                    } else {
                                        error!("OpenAI API key not configured for STT");
                                        let _ = transcription_tx
                                            .send(notice("OpenAI STT API key missing"));
                                    }
                                } else {
                                    error!("OpenAI configuration not found for STT");
                                    let _ = transcription_tx
                                        .send(notice("OpenAI STT configuration missing"));
                                }
                            }
                        }
                    }
                    SpeechCommand::StopTranscription(caller) => {
                        info!("Stopping transcription");

                        let _ =
                            transcription_tx.send(Self::notice(&caller, "Transcription stopped"));

                        match stt_provider.read().await.clone() {
                            STTProvider::Whisper => {
                                debug!("Whisper transcription stopped");
                            }
                            STTProvider::OpenAI => {
                                debug!("OpenAI transcription stopped");
                            }
                        }
                    }
                    SpeechCommand::ProcessAudioChunk(audio, caller) => {
                        // Off this loop, which serves everybody; one recording after
                        // another for each user.
                        uploads.retain(|_, u| !u.last.is_finished());
                        let user = caller.pubkey.clone();
                        let queue = uploads.remove(&user);
                        let waiting = queue
                            .as_ref()
                            .map(|q| Arc::clone(&q.waiting))
                            .unwrap_or_default();
                        if waiting.load(Ordering::SeqCst) >= MAX_UPLOADS {
                            info!("A recording was dropped: its user has {MAX_UPLOADS} waiting");
                            let _ = transcription_tx.send(Self::notice(
                                &caller,
                                "Too many recordings are waiting, so this one was not used.",
                            ));
                            uploads.extend(queue.map(|q| (user, q)));
                            continue;
                        }
                        waiting.fetch_add(1, Ordering::SeqCst);
                        let job = Self::transcribe_upload(
                            Arc::clone(&http_client),
                            Arc::clone(&settings),
                            stt_provider.read().await.clone(),
                            transcription_tx.clone(),
                            audio,
                            caller,
                        );
                        let counter = Arc::clone(&waiting);
                        let last = tokio::spawn(async move {
                            if let Some(q) = queue {
                                let _ = q.last.await;
                            }
                            job.await;
                            counter.fetch_sub(1, Ordering::SeqCst);
                        });
                        uploads.insert(user, Uploads { waiting, last });
                    }
                }
            }
        });
    }

    /// Stream synthesised speech to its listener. The error is a sentence for them; the
    /// service's own answer may quote the text, so it is not logged.
    async fn play(
        request: reqwest::RequestBuilder,
        listener: &str,
        audio_tx: broadcast::Sender<SpeechAudio>,
        answered: oneshot::Sender<()>,
    ) -> Result<(), &'static str> {
        const FAILED: &str = "The reply could not be spoken: the speech service did not answer.";
        let response = request.send().await;
        let _ = answered.send(());
        let response = response.map_err(|e| {
            error!(
                "PocketTts {}",
                if e.is_timeout() {
                    "timed out"
                } else {
                    "could not be reached"
                }
            );
            FAILED
        })?;
        if !response.status().is_success() {
            error!("PocketTts answered {}", response.status());
            return Err(FAILED);
        }
        if !spoken_reply::is_raw_sound(&response) {
            error!("PocketTts answered with something else than raw sound");
            return Err(FAILED);
        }
        let mut stream = Box::pin(response.bytes_stream());
        while let Some(item) = stream.next().await {
            let bytes = item.map_err(|_| {
                error!("PocketTts stopped in mid-reply");
                "The rest of the reply could not be spoken."
            })?;
            // Refused only when nobody is listening any more.
            let _ = audio_tx.send(SpeechAudio {
                listener: listener.to_string(),
                bytes: bytes.to_vec(),
            });
        }
        Ok(())
    }

    /// Transcribe one recording and act on it with its speaker's authority. Whatever
    /// goes wrong is said to the speaker.
    async fn transcribe_upload(
        http: Arc<Client>,
        settings: Arc<RwLock<AppFullSettings>>,
        provider: STTProvider,
        transcripts: broadcast::Sender<Transcript>,
        audio: Vec<u8>,
        caller: SpeechCaller,
    ) {
        let words = match provider {
            STTProvider::Whisper => match settings.read().await.whisper.clone() {
                Some(config) => speech_upload::whisper(&http, &config, audio).await,
                None => Err("This server has no transcription service configured."),
            },
            STTProvider::OpenAI => {
                let key = settings.read().await.openai.clone().and_then(|o| o.api_key);
                match key {
                    Some(key) => speech_upload::openai(&http, &key, audio).await,
                    None => Err("This server has no transcription service configured."),
                }
            }
        };
        let text = match words {
            Ok(text) if text.is_empty() => return,
            Ok(text) => text,
            Err(why) => {
                let _ = transcripts.send(Self::notice(&caller, why));
                return;
            }
        };
        let _ = transcripts.send(Self::spoken(&caller, &text));

        // Only Whisper's words have ever been read as commands here.
        if !matches!(provider, STTProvider::Whisper) || !Self::is_voice_command(&text) {
            return;
        }
        if let Ok(command) = VoiceCommand::parse(&text, Uuid::new_v4().to_string()) {
            debug!(
                "Executing voice command: {}",
                describe_intent(&command.parsed_intent)
            );
            let context = Arc::new(VoiceContextManager::new());
            let response =
                Self::execute_voice_command_with_context(command, context, &caller).await;
            let _ = transcripts.send(Self::notice(&caller, &format!("Response: {response}")));
        }
    }

    /// The recogniser for held speech. Its words go back to the socket that asked and
    /// never onto the transcript stream, whose listeners act on what they read.
    pub fn recogniser(&self) -> &Recogniser {
        &self.recogniser
    }

    /// The speech service as it is configured now.
    pub async fn voice(&self) -> SpeechVoice {
        speech_voice(process_env, self.settings.read().await.pocket_tts.as_ref())
    }

    /// Have `text` said for one listener ([`spoken_reply::speak`]).
    pub async fn reply(
        &self,
        text: &str,
        piece: impl AsyncFnMut(Vec<u8>) -> bool,
    ) -> Result<(), Silent> {
        let voice = self.voice().await;
        let said = spoken_reply::speak(&self.http_client, &voice, text, piece);
        tokio::time::timeout(MAX_REPLY_TIME, said)
            .await
            .unwrap_or(Err(Silent::Unusable))
    }

    pub async fn initialize(&self) -> VisionClawResult<()> {
        let command = SpeechCommand::Initialize;
        self.sender.lock().await.send(command).await.map_err(|e| {
            VisionClawError::Speech(VisionSpeechError::InitializationFailed(e.to_string()))
        })?;
        Ok(())
    }

    pub async fn send_message(&self, message: String) -> VisionClawResult<()> {
        let command = SpeechCommand::SendMessage(message);
        self.sender.lock().await.send(command).await.map_err(|e| {
            VisionClawError::Speech(VisionSpeechError::TTSFailed {
                text: "message".to_string(),
                reason: e.to_string(),
            })
        })?;
        Ok(())
    }

    /// Speak `text` to the user `listener` (a pubkey), and to nobody else.
    pub async fn text_to_speech(
        &self,
        text: String,
        options: SpeechOptions,
        listener: &str,
    ) -> VisionClawResult<()> {
        let command = SpeechCommand::TextToSpeech {
            text: text.clone(),
            options,
            listener: listener.to_string(),
        };
        self.sender.lock().await.send(command).await.map_err(|e| {
            // This error is logged and shown, so it says how much, not what.
            VisionClawError::Speech(VisionSpeechError::TTSFailed {
                text: format!("{} characters", text.chars().count()),
                reason: e.to_string(),
            })
        })?;
        Ok(())
    }

    pub async fn close(&self) -> VisionClawResult<()> {
        let command = SpeechCommand::Close;
        self.sender.lock().await.send(command).await.map_err(|e| {
            VisionClawError::Speech(VisionSpeechError::InitializationFailed(format!(
                "Failed to close speech service: {}",
                e
            )))
        })?;
        Ok(())
    }

    pub async fn set_tts_provider(&self, provider: TTSProvider) -> VisionClawResult<()> {
        let command = SpeechCommand::SetTTSProvider(provider.clone());
        self.sender.lock().await.send(command).await.map_err(|e| {
            VisionClawError::Speech(VisionSpeechError::ProviderConfigError {
                provider: format!("{:?}", provider),
                reason: e.to_string(),
            })
        })?;
        Ok(())
    }

    /// Every user's speech audio; the subscriber must pass on only what is for
    /// the user it serves.
    pub fn subscribe_to_audio(&self) -> broadcast::Receiver<SpeechAudio> {
        self.audio_tx.subscribe()
    }

    pub async fn get_tts_provider(&self) -> TTSProvider {
        self.tts_provider.read().await.clone()
    }

    pub async fn set_stt_provider(&self, provider: STTProvider) -> VisionClawResult<()> {
        let command = SpeechCommand::SetSTTProvider(provider.clone());
        self.sender.lock().await.send(command).await.map_err(|e| {
            VisionClawError::Speech(VisionSpeechError::ProviderConfigError {
                provider: format!("{:?}", provider),
                reason: e.to_string(),
            })
        })?;
        Ok(())
    }

    pub async fn start_transcription(
        &self,
        options: TranscriptionOptions,
        caller: SpeechCaller,
    ) -> VisionClawResult<()> {
        let command = SpeechCommand::StartTranscription(options, caller);
        self.sender.lock().await.send(command).await.map_err(|e| {
            VisionClawError::Speech(VisionSpeechError::STTFailed {
                reason: format!("Failed to start transcription: {}", e),
            })
        })?;
        Ok(())
    }

    pub async fn stop_transcription(&self, caller: SpeechCaller) -> VisionClawResult<()> {
        let command = SpeechCommand::StopTranscription(caller);
        self.sender.lock().await.send(command).await.map_err(|e| {
            VisionClawError::Speech(VisionSpeechError::STTFailed {
                reason: format!("Failed to stop transcription: {}", e),
            })
        })?;
        Ok(())
    }

    /// Transcribe audio from `caller`. A command in it runs with their authority.
    pub async fn process_audio_chunk(
        &self,
        audio_data: Vec<u8>,
        caller: SpeechCaller,
    ) -> VisionClawResult<()> {
        let command = SpeechCommand::ProcessAudioChunk(audio_data, caller);
        self.sender.lock().await.send(command).await.map_err(|e| {
            VisionClawError::Speech(VisionSpeechError::AudioProcessingFailed {
                reason: format!("Failed to process audio chunk: {}", e),
            })
        })?;
        Ok(())
    }

    /// Stop the speech being played to `listener`.
    pub async fn stop_speech(&self, listener: &str) -> VisionClawResult<()> {
        self.sender
            .lock()
            .await
            .send(SpeechCommand::StopSpeech {
                listener: listener.to_string(),
            })
            .await
            .map_err(|e| {
                VisionClawError::Speech(VisionSpeechError::InitializationFailed(e.to_string()))
            })
    }

    /// Every user's transcript lines; the subscriber must pass on only those of
    /// the user it serves.
    pub fn subscribe_to_transcriptions(&self) -> broadcast::Receiver<Transcript> {
        self.transcription_tx.subscribe()
    }

    fn spoken(speaker: &SpeechCaller, text: &str) -> Transcript {
        Transcript {
            speaker: speaker.clone(),
            text: text.to_string(),
            spoken: true,
        }
    }

    fn notice(speaker: &SpeechCaller, text: &str) -> Transcript {
        Transcript {
            speaker: speaker.clone(),
            text: text.to_string(),
            spoken: false,
        }
    }

    pub async fn process_voice_command(
        &self,
        text: String,
        caller: &SpeechCaller,
    ) -> VisionClawResult<String> {
        let session_id = Uuid::new_v4().to_string();

        if Self::is_voice_command(&text) {
            if let Ok(voice_cmd) = VoiceCommand::parse(&text, session_id) {
                let response = Self::execute_voice_command_with_context(
                    voice_cmd.clone(),
                    Arc::clone(&self.context_manager),
                    caller,
                )
                .await;

                let _ = self
                    .context_manager
                    .add_conversation_turn(
                        &voice_cmd.session_id,
                        text,
                        response.clone(),
                        Some(voice_cmd.parsed_intent),
                    )
                    .await;

                let contextual_response = self
                    .context_manager
                    .generate_contextual_response(&voice_cmd.session_id, &response)
                    .await;

                Ok(contextual_response)
            } else {
                Ok("Sorry, I couldn't understand that command.".to_string())
            }
        } else {
            Ok("That doesn't appear to be a voice command.".to_string())
        }
    }

    pub async fn get_conversation_context(
        &self,
        session_id: &str,
    ) -> Option<crate::actors::voice_commands::ConversationContext> {
        self.context_manager.get_context(session_id).await
    }

    pub async fn session_needs_follow_up(&self, session_id: &str) -> bool {
        self.context_manager.needs_follow_up(session_id).await
    }

    fn is_voice_command(text: &str) -> bool {
        let command_keywords = [
            "spawn",
            "agent",
            "status",
            "list",
            "stop",
            "add",
            "remove",
            "help",
            "show",
            "create",
            "delete",
            "query",
            "execute",
            "run",
            "node",
            "graph",
            "connect",
            "researcher",
            "coder",
            "analyst",
        ];

        let lower = text.to_lowercase();
        command_keywords
            .iter()
            .any(|keyword| lower.contains(keyword))
    }

    async fn execute_voice_command_with_context(
        voice_cmd: VoiceCommand,
        context_manager: Arc<VoiceContextManager>,
        caller: &SpeechCaller,
    ) -> String {
        if let Some(action) = VoiceAction::for_intent(&voice_cmd.parsed_intent) {
            if let Err(refusal) = authorise(caller, action) {
                return refusal.to_string();
            }
            info!("Voice command {action:?} accepted from {}", caller.pubkey);
        }
        let Some((mcp_host, mcp_port)) = crate::services::integration_config::mcp_target(
            crate::services::integration_config::process_env,
        ) else {
            info!("Voice command not executed: the MCP server is not configured (set MCP_HOST)");
            return "Agent commands are not available: no agent runtime is configured.".to_string();
        };
        let mcp_port = mcp_port.to_string();

        let session_id = context_manager
            .get_or_create_session(
                Some(voice_cmd.session_id.clone()),
                Some(caller.pubkey.clone()),
            )
            .await;

        match voice_cmd.parsed_intent {
            crate::actors::voice_commands::SwarmIntent::SpawnAgent { agent_type, .. } => {
                info!("Executing spawn agent command");


                match call_swarm_init(&mcp_host, &mcp_port, "mesh", 10, "balanced").await {
                    Ok(swarm_result) => {
                        let swarm_id = swarm_result.get("swarmId")
                            .and_then(|s| s.as_str())
                            .unwrap_or("default-swarm");


                        match call_agent_spawn(&mcp_host, &mcp_port, &agent_type, swarm_id).await {
                            Ok(_) => {

                                let mut params = std::collections::HashMap::new();
                                params.insert("agent_type".to_string(), agent_type.clone());
                                params.insert("swarm_id".to_string(), swarm_id.to_string());

                                let _ = context_manager.add_pending_operation(
                                    &session_id,
                                    "spawn_agent".to_string(),
                                    params,
                                    None,
                                ).await;

                                format!("Successfully spawned {} agent in swarm {}.", agent_type, swarm_id)
                            }
                            Err(e) => {
                                // Neither the type, which can be a word taken from speech, nor the
                                // error, which may quote it; mcp_connection logs the error's code.
                                error!("Failed to spawn an agent by voice");
                                format!("Failed to spawn {} agent. Error: {}", agent_type, e)
                            }
                        }
                    }
                    Err(e) => {
                        error!("Failed to initialize swarm: {}", e);
                        format!("Failed to initialize swarm for agent spawning. Error: {}", e)
                    }
                }
            },

            crate::actors::voice_commands::SwarmIntent::QueryStatus { .. } => {
                info!("Executing status query");

                match call_agent_list(&mcp_host, &mcp_port, "all").await {
                    Ok(agent_result) => {

                        let agent_count = agent_result.get("content")
                            .and_then(|c| c.as_array())
                            .map(|arr| arr.len())
                            .unwrap_or(0);

                        if agent_count > 0 {
                            format!("System status: {} agents active and operational.", agent_count)
                        } else {
                            "System status: No active agents found.".to_string()
                        }
                    }
                    Err(e) => {
                        error!("Failed to query agent status: {}", e);
                        format!("Failed to query system status. Error: {}", e)
                    }
                }
            },

            crate::actors::voice_commands::SwarmIntent::ListAgents => {
                info!("Executing list agents command");

                match call_agent_list(&mcp_host, &mcp_port, "all").await {
                    Ok(agent_result) => {

                        if let Some(content) = agent_result.get("content").and_then(|c| c.as_array()) {
                            let mut agent_names: Vec<String> = Vec::new();
                            for agent in content.iter() {
                                if let Some(text) = agent.get("text").and_then(|t| t.as_str()) {
                                    if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(text) {
                                        if let Some(agents) = parsed.get("agents").and_then(|a| a.as_array()) {
                                            for a in agents {
                                                if let Some(name) = a.get("name").and_then(|n| n.as_str()) {
                                                    agent_names.push(name.to_string());
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            if agent_names.is_empty() {
                                "No agents are currently active.".to_string()
                            } else {
                                format!("Active agents: {}.", agent_names.join(", "))
                            }
                        } else {
                            "No agents found in the system.".to_string()
                        }
                    }
                    Err(e) => {
                        error!("Failed to list agents: {}", e);
                        format!("Failed to list agents. Error: {}", e)
                    }
                }
            },

            crate::actors::voice_commands::SwarmIntent::ExecuteTask { description, priority } => {
                info!("Executing spoken task of {} characters, priority {:?}", description.chars().count(), priority);

                let priority_str = match priority {
                    crate::actors::voice_commands::TaskPriority::Critical => "critical",
                    crate::actors::voice_commands::TaskPriority::High => "high",
                    crate::actors::voice_commands::TaskPriority::Medium => "medium",
                    crate::actors::voice_commands::TaskPriority::Low => "low",
                };

                match call_task_orchestrate(&mcp_host, &mcp_port, &description, Some(priority_str), Some("balanced")).await {
                    Ok(task_result) => {
                        let task_id = task_result.get("taskId")
                            .and_then(|id| id.as_str())
                            .unwrap_or("unknown");


                        let mut params = std::collections::HashMap::new();
                        params.insert("task_id".to_string(), task_id.to_string());
                        params.insert("description".to_string(), description.clone());
                        params.insert("priority".to_string(), priority_str.to_string());

                        let _ = context_manager.add_pending_operation(
                            &session_id,
                            "execute_task".to_string(),
                            params,
                            Some(time::now() + chrono::Duration::minutes(30)),
                        ).await;

                        format!("Task '{}' has been assigned to the swarm with ID: {}.", description, task_id)
                    }
                    Err(e) => {
                        // The server's message may quote the task; the
                        // connection has logged its error code.
                        error!("Failed to orchestrate a spoken task of {} characters", description.chars().count());
                        format!("Failed to execute task '{}'. Error: {}", description, e)
                    }
                }
            },

            crate::actors::voice_commands::SwarmIntent::Help => {
                "You can ask me to spawn agents, check status, list agents, or execute tasks. Just speak naturally!".to_string()
            },

            _ => {
                "Command received but not yet implemented.".to_string()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    /// The environment is the whole process's, so this runs once more in one of its own, where
    /// the proxy is an address at which nobody listens.
    #[tokio::test]
    async fn no_proxy_of_the_environment_is_given_the_words() {
        use crate::services::voice_intent_client::VoiceIntentClient;
        const INSIDE: &str = "VISIONCLAW_TEST_BEHIND_A_PROXY";
        if std::env::var_os(INSIDE).is_none() {
            let mut again = tokio::process::Command::new(std::env::current_exe().unwrap());
            again.args([
                "no_proxy_of_the_environment_is_given_the_words",
                "--nocapture",
            ]);
            for name in ["NO_PROXY", "no_proxy", "REQUEST_METHOD"] {
                again.env_remove(name);
            }
            for name in ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
                again.env(name, "http://127.0.0.1:1");
            }
            let ran = again.env(INSIDE, "1").output().await.unwrap();
            let said = String::from_utf8_lossy(&ran.stdout).into_owned();
            assert!(ran.status.success(), "{said}");
            assert!(said.contains("1 passed"), "{said}");
            return;
        }
        let service = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", service.local_addr().unwrap());
        assert!(Client::new().get(&url).send().await.is_err(), "no proxy");
        let voice = SpeechVoice {
            url: Some(url.clone()),
            voice: "v".into(),
        };
        let client = speech_client();
        tokio::select! {
            r = spoken_reply::speak(&client, &voice, "Hello.", async |_| true) => panic!("{r:?}"),
            asked = service.accept() => drop(asked.unwrap()),
        }
        let intents = VoiceIntentClient::new(url, nostr_sdk::Keys::generate(), None);
        let did = format!("did:nostr:{}", "1".repeat(64));
        tokio::select! {
            r = intents.dispatch("find it", &did, &did, 1000) => panic!("{:?}", r.is_ok()),
            asked = service.accept() => drop(asked.unwrap()),
        }
    }

    #[tokio::test]
    async fn no_speech_service_can_send_the_words_on_to_another_address() {
        use tokio::net::TcpListener;
        for status in [301, 302, 303, 307, 308] {
            let elsewhere = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let to = format!("http://{}/v1/audio/speech", elsewhere.local_addr().unwrap());
            let service = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let voice = SpeechVoice {
                url: Some(format!("http://{}", service.local_addr().unwrap())),
                voice: "v".into(),
            };
            tokio::spawn(async move {
                let (mut sock, _) = service.accept().await.unwrap();
                let _ = tokio::io::AsyncReadExt::read(&mut sock, &mut [0; 4096]).await;
                let answer = format!(
                    "HTTP/1.1 {status} Elsewhere\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n"
                );
                let _ = sock.write_all(answer.as_bytes()).await;
            });
            let client = speech_client();
            let said = spoken_reply::speak(&client, &voice, "Hello.", async |_| true);
            tokio::select! {
                said = said => assert_eq!(said, Err(Silent::Unusable), "{status}"),
                _ = elsewhere.accept() => panic!("{status} was followed"),
            }
        }
    }

    const SENTENCE: &str = "Remind Marguerite that the zirconium invoice is overdue";
    const SPAWN: &str = "Spawn agent Marguerite";
    const CHILD: &str = "VISIONCLAW_TEST_SPOKEN_TASK_LOG";

    /// Keeps every line logged, at every level.
    struct Capture(std::sync::Mutex<Vec<String>>);

    impl log::Log for Capture {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, record: &log::Record) {
            let line = format!("{} {}", record.target(), record.args());
            self.0.lock().unwrap().push(line);
        }
        fn flush(&self) {}
    }

    static LOG: Capture = Capture(std::sync::Mutex::new(Vec::new()));

    /// An MCP server that quotes the request in its reply: as an error for the
    /// first task and for every agent spawn, as a result after that.
    async fn echoing_mcp_server() -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let mut tasks = 0;
            while let Ok((stream, _)) = listener.accept().await {
                let (read, mut write) = stream.into_split();
                let mut lines = BufReader::new(read).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let request: serde_json::Value = serde_json::from_str(&line).unwrap();
                    let mut reply = json!({"jsonrpc": "2.0", "id": request["id"]});
                    if request["method"] == "initialize" {
                        reply["result"] = json!({"protocolVersion": "2024-11-05"});
                    } else {
                        let quoted = request["params"].clone();
                        let spawn = quoted["name"] == "agent_spawn";
                        tasks += usize::from(quoted["name"] == "task_orchestrate");
                        if spawn || tasks == 1 {
                            reply["error"] = json!({"code": -32001, "message": quoted.to_string()});
                        } else {
                            reply["result"] = json!({"taskId": "t-1", "echo": quoted});
                        }
                    }
                    let reply = format!("{reply}\n");
                    write.write_all(reply.as_bytes()).await.unwrap();
                }
            }
        });
        port
    }

    /// The body of the process [`a_spoken_task_is_never_logged`] starts, which
    /// owns its logger and environment; an ordinary run returns at once.
    #[tokio::test]
    async fn spoken_task_log_body() {
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        log::set_logger(&LOG).unwrap();
        log::set_max_level(log::LevelFilter::Trace);
        let [host, _, port] = crate::services::integration_config::MCP_VARIABLES;
        std::env::set_var(host, "127.0.0.1");
        std::env::set_var(port, echoing_mcp_server().await.to_string());
        let caller = SpeechCaller {
            pubkey: "ab".repeat(32),
            access: crate::utils::auth::AccessLevel::Admin,
        };

        let mut replies = Vec::new();
        for _ in 0..2 {
            let command = VoiceCommand::parse(SENTENCE, "session".into()).unwrap();
            debug!("{}", describe_intent(&command.parsed_intent));
            let context = Arc::new(VoiceContextManager::new());
            replies.push(
                SpeechService::execute_voice_command_with_context(command, context, &caller).await,
            );
        }
        assert!(replies[0].starts_with("Failed to execute"), "{replies:?}");
        assert!(replies[1].contains("t-1"), "{replies:?}");

        // The type of agent asked for can be any word that was said.
        let command = VoiceCommand::parse(SPAWN, "session".into()).unwrap();
        debug!("{}", describe_intent(&command.parsed_intent));
        let context = Arc::new(VoiceContextManager::new());
        let reply =
            SpeechService::execute_voice_command_with_context(command, context, &caller).await;
        assert!(reply.starts_with("Failed to spawn"), "{reply}");

        let lines = LOG.0.lock().unwrap().clone();
        let said: Vec<_> = lines
            .iter()
            .filter(|l| {
                let line = l.to_lowercase();
                ["marguerite", "zirconium", "invoice"]
                    .iter()
                    .any(|w| line.contains(w))
            })
            .collect();
        assert!(said.is_empty(), "the log repeats what was said: {said:#?}");
        // The log was being captured, and still says what happened.
        let length = format!("task of {} characters", SENTENCE.chars().count());
        for expected in [length.as_str(), "task_orchestrate", "-32001"] {
            assert!(
                lines.iter().any(|l| l.contains(expected)),
                "{expected} not in {lines:#?}"
            );
        }
        println!("checked {} log lines", lines.len());
    }

    #[test]
    fn a_spoken_task_is_never_logged() {
        let body = "services::speech_service::tests::spoken_task_log_body";
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([body, "--exact", "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && text.contains("log lines"),
            "{text}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
