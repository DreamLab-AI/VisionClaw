use crate::actors::messages::{GetBotsGraphData, GetSettings};
use crate::app_state::AppState;
use crate::handlers::socket_flow_handler::ws_auth;
use crate::handlers::socket_flow_handler::ws_upgrade::Standing;
use crate::services::nostr_service::NostrService;
use crate::services::speech_recogniser::{
    Permit, Unheard, MAX_UTTERANCE, MAX_UTTERANCE_BYTES, SAMPLE_RATE,
};
use crate::services::spoken_reply::Silent;
use crate::services::voice_authority::{authorise, VoiceAction};
use crate::services::voice_task::{
    name_warning, proposal_id, task_text, Gate, NotSent, Proposal, Task, TaskStanding,
    PROPOSAL_LIFE,
};
use crate::types::speech::{SpeechAudio, SpeechCaller, SpeechOptions, Transcript};
use crate::utils::auth::{effective_access_level, AccessLevel};
use actix::prelude::*;
use actix_web::{web, HttpRequest, HttpResponse};
use actix_web_actors::ws;
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use log::{debug, error, info, warn};
use nostr_bbs_core::event::NostrEvent;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};
// DEPRECATED: HybridHealthManager removed - use TaskOrchestratorActor instead
use tokio::sync::broadcast;

// Constants for heartbeat
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(5);
const CLIENT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a socket may stay unsigned before it is closed. The web client signs
/// before it dials, so this only has to cover a client that signs afterwards.
const AUTH_DEADLINE: Duration = Duration::from_secs(10);
/// Largest frame accepted: about a minute of the web client's 128 kbit/s
/// recording, which it sends as one frame.
pub(crate) const MAX_FRAME_BYTES: usize = 1024 * 1024;
/// What speaking needs: it uses the transcription and synthesis services, which
/// over HTTP is a write. Asked at sign-in and again for every frame.
const SPEECH_LEVEL: AccessLevel = AccessLevel::WriteGraph;
/// Safe to show: says nothing about which role is missing.
const NOT_PERMITTED: &str = "Speech is not permitted for your account.";
/// What one connection may send in each [`FRAME_WINDOW`].
const MAX_FRAMES_PER_WINDOW: u32 = 200;
const MAX_BYTES_PER_WINDOW: usize = 4 * MAX_FRAME_BYTES;
const FRAME_WINDOW: Duration = Duration::from_secs(10);
/// How long after its start an utterance is given up if its end does not come: the
/// longest one, and some for the network.
const UTTERANCE_DEADLINE: Duration = Duration::from_secs(MAX_UTTERANCE.as_secs() + 3);
/// How long a piece of a spoken reply waits before it is offered again to a client that has
/// not read what came before.
const NO_ROOM_WAIT: Duration = Duration::from_millis(50);
/// The one form of audio an utterance is taken in.
const UTTERANCE_FORMAT: &str = "pcm_s16le";

// Define message types
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TextToSpeechRequest {
    text: String,
    voice: Option<String>,
    speed: Option<f32>,
    stream: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct STTActionRequest {
    action: String,
    language: Option<String>,
    model: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VoiceCommandRequest {
    text: String,
    session_id: Option<String>,
    respond_via_voice: Option<bool>,
    /// COM-15 / D6: the selected agent's `did:nostr` this command is addressed
    /// to. When present (and canonical), the command takes the governed voice
    /// path (signed 31402 → `/v1/voice-intent` → PocketTts ack) instead of the
    /// global settings assistant. Threaded from the client graph selection
    /// through the PTT-start binding.
    actor_did: Option<String>,
    /// V3 (PRD-023 WP-10): the STT confidence for this utterance, normalised to
    /// `[0, 1]`. When present and below the configured threshold, the governed
    /// path holds the command for a clarification turn instead of dispatching.
    /// Absent (`None`) means the STT layer reported no confidence — the command
    /// is not blocked on missing telemetry (the intent gate still applies).
    confidence: Option<f32>,
}

/// COM-15 / D6: the PTT-start binding message. Threads the selected agent's
/// `did:nostr` (from graph selection) onto this socket's `AudioRouter` session
/// so a following spoken command has a verifiable target.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetPttRequest {
    active: bool,
    actor_did: Option<String>,
}

/// V3 (PRD-023 WP-10): the outcome of the governed voice path's confidence gate.
enum GovernedVoiceResult {
    /// The gate passed (or the repair resolved) — the command dispatched; carries
    /// the spoken acknowledgement text.
    Dispatched(String),
    /// The gate held the utterance — the system spoke a clarification and did NOT
    /// dispatch; carries the clarification prompt and the ambiguous slot name.
    Clarified { prompt: String, slot: String },
}

/// Begins, ends or cancels held speech (ADR-2262). The binary frames between a start
/// and its end are its audio.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UtteranceRequest {
    /// The client's own number for it, given back in every answer.
    id: u64,
    format: Option<String>,
    sample_rate: Option<usize>,
}

/// Asks for a sentence as speech, for this socket alone, or stops it (ADR-2262).
#[derive(Debug, Deserialize)]
struct SpeakRequest {
    /// The client's own number for it, given back with every piece.
    id: u64,
    #[serde(default)]
    text: String,
}

/// Asks for a task to be proposed. It starts nothing.
#[derive(Deserialize)]
struct TaskProposal {
    /// The client's own number for it, given back in the answer.
    id: u64,
    /// The agent's wire id.
    agent: u32,
    text: String,
}

/// Names a proposal, or a task made of one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskNamed {
    #[serde(rename = "type")]
    _kind: String,
    proposal: String,
}

/// Confirms a proposal: the event that the asker's key signed over what their card showed.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskConfirmation {
    #[serde(rename = "type")]
    _kind: String,
    proposal: String,
    signed: NostrEvent,
}

/// Asks for a kept task to be proposed once more.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskAgain {
    #[serde(rename = "type")]
    _kind: String,
    id: u64,
    proposal: String,
}

/// Held speech of which the end has not come. Dropping it frees its user to begin again.
struct OpenUtterance {
    id: u64,
    pcm: Vec<u8>,
    permit: Permit,
    deadline: SpawnHandle,
}

/// Who a socket speaks for.
#[derive(Debug, Clone)]
struct SocketUser {
    pubkey: String,
    /// Set for the development identities, which hold no role in the store and
    /// are admins, as on `/wss`. Always `false` in a release build.
    dev_admin: bool,
}

impl SocketUser {
    /// This user with the access level their role gives them now, so a role
    /// change reaches the next utterance on an open socket.
    async fn caller(self, nostr: Option<web::Data<NostrService>>) -> SpeechCaller {
        let access = match nostr {
            _ if self.dev_admin => AccessLevel::Admin,
            Some(nostr) => effective_access_level(&self.pubkey, &nostr).await,
            None => AccessLevel::ReadOnly,
        };
        SpeechCaller {
            pubkey: self.pubkey,
            access,
        }
    }
}

/// Frames and bytes received in the current window.
struct FrameBudget {
    since: Instant,
    frames: u32,
    bytes: usize,
}

impl FrameBudget {
    fn new(now: Instant) -> Self {
        Self {
            since: now,
            frames: 0,
            bytes: 0,
        }
    }

    /// Count one frame; `false` when the connection is over its allowance.
    fn admit(&mut self, bytes: usize, now: Instant) -> bool {
        if now.duration_since(self.since) >= FRAME_WINDOW {
            *self = Self::new(now);
        }
        self.frames += 1;
        self.bytes += bytes;
        self.frames <= MAX_FRAMES_PER_WINDOW && self.bytes <= MAX_BYTES_PER_WINDOW
    }
}

/// Sound on its way to one client, as far as is known. A client that does not read makes the
/// server keep what it is sent, so sound is followed by pings, and what a ping comes after has
/// been read once its pong is here. Their content cannot be guessed.
#[derive(Default)]
struct Untaken {
    bytes: usize,
    /// Since the last ping.
    unmarked: usize,
    pings: VecDeque<([u8; 16], usize)>,
}

impl Untaken {
    /// The most sound of a spoken reply kept for one socket: some four seconds as sent.
    const ROOM: usize = 256 * 1024;
    /// The same for the older way, which cannot be made to wait: what has no room is left out.
    const BROADCAST_ROOM: usize = 4 * 1024 * 1024;
    const PING_AFTER: usize = 64 * 1024;

    fn has_room(&self, bytes: usize, room: usize) -> bool {
        self.bytes + bytes <= room
    }

    /// Count what is sent; answers the content of a ping to send after it, if one is due.
    fn sent(&mut self, bytes: usize) -> Option<[u8; 16]> {
        self.bytes += bytes;
        self.unmarked += bytes;
        if self.unmarked < Self::PING_AFTER {
            return None;
        }
        let ping = uuid::Uuid::new_v4().into_bytes();
        self.pings
            .push_back((ping, std::mem::take(&mut self.unmarked)));
        Some(ping)
    }

    fn pong(&mut self, content: &[u8]) {
        if let Some(at) = self.pings.iter().position(|(ping, _)| ping == content) {
            self.bytes -= self
                .pings
                .drain(..=at)
                .map(|(_, bytes)| bytes)
                .sum::<usize>();
        }
    }
}

pub struct SpeechSocket {
    id: String,
    app_state: Arc<AppState>,
    heartbeat: Instant,
    /// The verified user. `None` until the upgrade or an `authenticate` frame
    /// proves one. While it is `None` every other frame is discarded, nothing
    /// is subscribed to, and the socket is closed at `AUTH_DEADLINE`.
    user: Option<SocketUser>,
    /// Whether the transcript and audio streams are being forwarded.
    listening: bool,
    budget: FrameBudget,
    /// Set for good by the first frame about an utterance, readable or not. From then on a binary frame belongs
    /// to the open utterance or to nothing: a late one is never taken for a recording.
    holds_to_talk: bool,
    utterance: Option<OpenUtterance>,
    /// The utterance being recognised, which its id cancels.
    recognising: Option<(u64, SpawnHandle)>,
    /// The reply being spoken; another takes its place.
    speaking: Option<SpawnHandle>,
    /// The task that waits for its confirmation.
    gate: Gate,
    /// The proposal being made; another takes its place.
    proposing: Option<SpawnHandle>,
    untaken: Untaken,
    /// HTTP-equivalent URL of the upgrade request: the NIP-98 `u` tag the
    /// client must have signed, as on the graph socket.
    connection_url: String,
    /// Where a sign-in by frame is recorded, so that the socket ends with it.
    standing: Standing,
    /// True only when `DEV_AUTH_LOOPBACK=1` and the peer is loopback. Gates the
    /// literal `dev-session-token`, never accepted ungated. Dev/dev-auth builds only.
    #[cfg(any(debug_assertions, feature = "dev-auth"))]
    dev_bypass_ok: bool,
}

impl SpeechSocket {
    /// `pubkey` is the identity the upgrade proved, if it carried one.
    pub(crate) fn new(
        id: String,
        app_state: Arc<AppState>,
        pubkey: Option<String>,
        connection_url: String,
        standing: Standing,
        #[cfg(any(debug_assertions, feature = "dev-auth"))] dev_bypass_ok: bool,
    ) -> Self {
        Self {
            id,
            app_state,
            heartbeat: Instant::now(),
            user: pubkey.map(|pubkey| SocketUser {
                pubkey,
                dev_admin: false,
            }),
            listening: false,
            budget: FrameBudget::new(Instant::now()),
            holds_to_talk: false,
            utterance: None,
            recognising: None,
            speaking: None,
            gate: Gate::default(),
            proposing: None,
            untaken: Untaken::default(),
            connection_url,
            standing,
            #[cfg(any(debug_assertions, feature = "dev-auth"))]
            dev_bypass_ok,
        }
    }

    /// The signed-in user, or a refusal sent to the client and `None`.
    fn signed_in(
        &self,
        ctx: &mut ws::WebsocketContext<Self>,
        msg_type: &str,
    ) -> Option<SocketUser> {
        if self.user.is_none() {
            warn!(
                "[SpeechSocket] {} refused '{}' before authenticate",
                self.id, msg_type
            );
            ctx.text(
                json!({
                    "type": "error",
                    "message": "authentication required: send {\"type\":\"authenticate\",\"event\":\"<base64 NIP-98>\"} first"
                })
                .to_string(),
            );
        }
        self.user.clone()
    }

    /// Close with a reason the client can read.
    fn close(ctx: &mut ws::WebsocketContext<Self>, code: ws::CloseCode, why: &str) {
        ctx.close(Some(ws::CloseReason {
            code,
            description: Some(why.to_string()),
        }));
        ctx.stop();
    }

    /// Take on a verified identity: confirm it to the client and, the first
    /// time, start forwarding that user's transcripts and speech.
    fn sign_in(&mut self, user: SocketUser, ctx: &mut ws::WebsocketContext<Self>) {
        info!("[SpeechSocket] {} signed in as {}", self.id, user.pubkey);
        ctx.text(json!({"type": "authenticate_success", "pubkey": user.pubkey}).to_string());
        self.user = Some(user);
        if self.listening {
            return;
        }
        let Some(speech) = self.app_state.speech_service.as_ref() else {
            return;
        };
        self.listening = true;
        self.forward(speech.subscribe_to_audio(), ctx);
        self.forward(speech.subscribe_to_transcriptions(), ctx);
    }

    /// Hand every item of a service-wide stream to this actor, whose handler
    /// sends on only what belongs to its user.
    fn forward<T>(&self, mut rx: broadcast::Receiver<T>, ctx: &mut ws::WebsocketContext<Self>)
    where
        T: Clone + Send + 'static,
        Self: Handler<Streamed<T>>,
    {
        let addr = ctx.address();
        ctx.spawn(
            async move {
                loop {
                    match rx.recv().await {
                        Ok(item) => {
                            if addr.send(Streamed(item)).await.is_err() {
                                break;
                            }
                        }
                        Err(broadcast::error::RecvError::Lagged(n)) => {
                            warn!("[SpeechSocket] stream lagged, {n} items skipped");
                        }
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
            .into_actor(self),
        );
    }

    fn is_for_our_user(&self, pubkey: &str) -> bool {
        self.user.as_ref().is_some_and(|u| u.pubkey == pubkey)
    }

    /// Hold further frames until the role `user` has now is known, then handle
    /// this one with it, or refuse it.
    fn as_speaker(
        &self,
        user: SocketUser,
        ctx: &mut ws::WebsocketContext<Self>,
        handle: impl FnOnce(&mut Self, SpeechCaller, &mut ws::WebsocketContext<Self>) + 'static,
    ) {
        let nostr = self.app_state.nostr_service.clone();
        ctx.wait(
            actix::fut::wrap_future::<_, Self>(user.caller(nostr)).map(|caller, act, ctx| {
                if caller.access.has_permission(&SPEECH_LEVEL) {
                    handle(act, caller, ctx);
                } else {
                    warn!("[SpeechSocket] {} may not use speech", caller.pubkey);
                    act.drop_utterance(ctx);
                    act.drop_proposal(ctx);
                    ctx.text(json!({"type": "error", "message": NOT_PERMITTED}).to_string());
                }
            }),
        );
    }

    /// Transcribe audio from a signed-in speaker.
    fn handle_audio(
        &mut self,
        caller: SpeechCaller,
        audio: Vec<u8>,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        debug!("[SpeechSocket] {} bytes of audio", audio.len());
        if let Some(speech_service) = self.app_state.speech_service.clone() {
            ctx.spawn(
                async move {
                    if let Err(e) = speech_service.process_audio_chunk(audio, caller).await {
                        error!("Failed to process audio chunk: {}", e);
                    }
                }
                .into_actor(self),
            );
        }
    }

    fn answer_utterance(ctx: &mut ws::WebsocketContext<Self>, id: u64, state: &str) {
        ctx.text(json!({"type": "utterance", "id": id, "state": state}).to_string());
    }

    fn refuse_utterance(ctx: &mut ws::WebsocketContext<Self>, id: u64, why: Unheard) {
        ctx.text(
            json!({
                "type": "utterance",
                "id": id,
                "state": "failed",
                "code": why.code(),
                "message": why.message()
            })
            .to_string(),
        );
    }

    /// Forget the open utterance and its audio.
    fn drop_utterance(&mut self, ctx: &mut ws::WebsocketContext<Self>) -> Option<u64> {
        let open = self.utterance.take()?;
        ctx.cancel_future(open.deadline);
        Some(open.id)
    }

    fn start_utterance(
        &mut self,
        caller: SpeechCaller,
        asked: UtteranceRequest,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        // A client that begins again has given up the one before.
        self.drop_utterance(ctx);
        let id = asked.id;
        if asked.format.as_deref() != Some(UTTERANCE_FORMAT)
            || asked.sample_rate != Some(SAMPLE_RATE)
        {
            return Self::refuse_utterance(ctx, id, Unheard::BadFormat);
        }
        let permit = match self.app_state.speech_service.as_ref() {
            Some(speech) => speech.recogniser().begin(&caller.pubkey, Instant::now()),
            None => Err(Unheard::NotConfigured),
        };
        match permit {
            Ok(permit) => {
                let deadline = ctx.run_later(UTTERANCE_DEADLINE, |act, ctx| {
                    if let Some(open) = act.utterance.take() {
                        Self::refuse_utterance(ctx, open.id, Unheard::TooLong);
                    }
                });
                self.utterance = Some(OpenUtterance {
                    id,
                    pcm: Vec::new(),
                    permit,
                    deadline,
                });
                Self::answer_utterance(ctx, id, "listening");
            }
            Err(why) => Self::refuse_utterance(ctx, id, why),
        }
    }

    fn utterance_audio(&mut self, audio: &[u8], ctx: &mut ws::WebsocketContext<Self>) {
        let Some(open) = self.utterance.as_mut() else {
            return;
        };
        if open.pcm.len() + audio.len() > MAX_UTTERANCE_BYTES {
            if let Some(id) = self.drop_utterance(ctx) {
                Self::refuse_utterance(ctx, id, Unheard::TooLong);
            }
            return;
        }
        open.pcm.extend_from_slice(audio);
    }

    /// The control was let go: have the words recognised and answer this socket alone.
    fn end_utterance(&mut self, id: u64, ctx: &mut ws::WebsocketContext<Self>) {
        // One that was refused or given up has had its answer.
        let Some(open) = self.utterance.take_if(|open| open.id == id) else {
            return;
        };
        ctx.cancel_future(open.deadline);
        let Some(speech) = self.app_state.speech_service.clone() else {
            return;
        };
        Self::answer_utterance(ctx, id, "recognising");
        let (pcm, permit) = (open.pcm, open.permit);
        let task = ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                let words = speech.recogniser().words(&pcm).await;
                drop(permit);
                words
            })
            .map(move |words, act, ctx| {
                act.recognising = None;
                match words {
                    Ok(text) => ctx.text(
                        json!({"type": "utterance", "id": id, "state": "heard", "text": text})
                            .to_string(),
                    ),
                    Err(why) => Self::refuse_utterance(ctx, id, why),
                }
            }),
        );
        self.recognising = Some((id, task));
    }

    fn cancel_utterance(&mut self, id: u64, ctx: &mut ws::WebsocketContext<Self>) {
        if self.utterance.as_ref().is_some_and(|open| open.id == id) {
            self.drop_utterance(ctx);
        }
        if let Some((_, task)) = self.recognising.take_if(|(of, _)| *of == id) {
            ctx.cancel_future(task);
        }
        Self::answer_utterance(ctx, id, "cancelled");
    }

    /// Have a sentence spoken to this socket and no other of its user.
    fn speak(
        &mut self,
        user: SocketUser,
        asked: SpeakRequest,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        self.stop_speaking(ctx);
        let nostr = self.app_state.nostr_service.clone();
        let id = asked.id;
        let speech = self.app_state.speech_service.clone();
        let socket = ctx.address();
        let task = ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                let Some(speech) = speech else {
                    return Err(Silent::NotConfigured);
                };
                speech
                    .reply(&asked.text, async |pcm| {
                        // Somebody who may no longer speak is not spoken to either.
                        let caller = user.clone().caller(nostr.clone()).await;
                        if !caller.access.has_permission(&SPEECH_LEVEL) {
                            return false;
                        }
                        let mut waiting = Some(pcm);
                        // Read no faster than the client does. `MAX_REPLY_TIME` ends it.
                        while let Some(pcm) = waiting.take() {
                            match socket.send(SpokenPiece { id, pcm }).await {
                                Ok(Some(back)) => {
                                    waiting = Some(back);
                                    tokio::time::sleep(NO_ROOM_WAIT).await;
                                }
                                Ok(None) => {}
                                Err(_) => return false,
                            }
                        }
                        true
                    })
                    .await
            })
            .map(move |said, act, ctx| {
                act.speaking = None;
                ctx.text(
                    match said {
                        Ok(()) => json!({"type": "spoken", "id": id, "state": "end"}),
                        Err(why) => json!({
                            "type": "spoken", "id": id, "state": "failed", "code": why.code()
                        }),
                    }
                    .to_string(),
                );
            }),
        );
        self.speaking = Some(task);
    }

    fn stop_speaking(&mut self, ctx: &mut ws::WebsocketContext<Self>) {
        if let Some(task) = self.speaking.take() {
            ctx.cancel_future(task);
        }
    }

    fn drop_proposal(&mut self, ctx: &mut ws::WebsocketContext<Self>) {
        self.gate.clear();
        if let Some(task) = self.proposing.take() {
            ctx.cancel_future(task);
        }
    }

    fn may_give_tasks(caller: &SpeechCaller) -> Result<(), NotSent> {
        authorise(caller, VoiceAction::AddressAgent)
            .map_err(|why| NotSent::new("not_permitted", why.to_string()))
    }

    /// Show what would be sent, and to whom. The agent is the one on this server's roster
    /// under the number the client was sent, with the key the roster has for it.
    fn propose_task(
        &mut self,
        caller: SpeechCaller,
        asked: TaskProposal,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        self.drop_proposal(ctx);
        if let Err(why) = Self::may_give_tasks(&caller) {
            return Self::answer_proposal(ctx, asked.id, json!(TaskStanding::NotSent(why)));
        }
        let state = self.app_state.clone();
        let number = asked.id;
        let proposal = async move {
            let text = task_text(&asked.text)?;
            let (agent_name, agent, warning) = Self::agent_on_roster(&state, asked.agent).await?;
            let task = Task {
                id: proposal_id(),
                asker: caller.pubkey,
                agent,
                agent_name,
                text,
                warning,
            };
            let to = state.task_receiver.destination(&task).await?;
            Ok::<_, NotSent>(Proposal {
                task,
                to,
                node: asked.agent,
                again: None,
            })
        };
        let made = ctx.spawn(actix::fut::wrap_future::<_, Self>(proposal).map(
            move |made, act, ctx| {
                act.proposing = None;
                match made {
                    Ok(made) => act.show_proposal(number, made, ctx),
                    Err(why) => {
                        Self::answer_proposal(ctx, number, json!(TaskStanding::NotSent(why)))
                    }
                }
            },
        ));
        self.proposing = Some(made);
    }

    fn answer_proposal(
        ctx: &mut ws::WebsocketContext<Self>,
        number: u64,
        mut answer: serde_json::Value,
    ) {
        answer["type"] = json!("task");
        answer["id"] = json!(number);
        ctx.text(answer.to_string());
    }

    fn show_proposal(&mut self, number: u64, made: Proposal, ctx: &mut ws::WebsocketContext<Self>) {
        let answer = json!({
            "state": "proposed",
            "proposal": made.task.id,
            "agent": made.task.agent_name,
            "key": made.task.agent,
            "warning": made.task.warning,
            "text": made.task.text,
            "to": made.to,
            "again": made.again,
            "seconds": PROPOSAL_LIFE.as_secs()
        });
        self.gate.propose(made, Instant::now());
        Self::answer_proposal(ctx, number, answer);
    }

    /// Propose a kept task once more, on a new card. One that is being taken back needs
    /// none: what is handed over again takes its card off the board.
    fn propose_again(
        &mut self,
        caller: SpeechCaller,
        asked: TaskAgain,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        self.drop_proposal(ctx);
        if let Err(why) = Self::may_give_tasks(&caller) {
            return Self::answer_proposal(ctx, asked.id, json!(TaskStanding::NotSent(why)));
        }
        let receiver = self.app_state.task_receiver.clone();
        if let Some((mut task, to)) = receiver.kept(&caller.pubkey, &asked.proposal) {
            task.id = proposal_id();
            let again = Some(asked.proposal);
            // The agent was chosen for the first card; this one has no number.
            let made = Proposal {
                task,
                to,
                node: 0,
                again,
            };
            return self.show_proposal(asked.id, made, ctx);
        }
        let socket = ctx.address();
        actix_web::rt::spawn(async move {
            let id = asked.proposal;
            let standing = receiver.again(&caller.pubkey, &id, false).await;
            socket.do_send(TaskTold { id, standing });
        });
    }

    /// The name and key of the agent the roster has under `wire_id`, and what to say of the
    /// name.
    async fn agent_on_roster(
        state: &AppState,
        wire_id: u32,
    ) -> Result<(String, String, String), NotSent> {
        let roster = match state.graph_service_addr.send(GetBotsGraphData).await {
            Ok(Ok(roster)) => roster,
            _ => {
                return Err(NotSent::new(
                    "roster_unavailable",
                    "The server cannot look up its agents now.",
                ))
            }
        };
        let key_of = |node: &crate::models::node::Node| {
            let did = node.metadata.get("did_nostr")?;
            did.strip_prefix("did:nostr:").map(str::to_ascii_lowercase)
        };
        let agent = roster
            .nodes
            .iter()
            .find(|node| node.id == wire_id)
            .ok_or_else(|| NotSent::new("agent_gone", "That agent is no longer here."))?;
        if agent.label.trim().is_empty() {
            return Err(NotSent::new(
                "agent_without_name",
                "That agent has no name to show you, so it takes no tasks here.",
            ));
        }
        let key = key_of(agent).ok_or_else(|| {
            NotSent::new(
                "agent_without_identity",
                format!(
                    "{} has no identity in the forum, so it takes no tasks.",
                    agent.label
                ),
            )
        })?;
        let others: Vec<_> = roster
            .nodes
            .iter()
            .filter(|node| node.id != wire_id)
            .map(|node| (node.label.as_str(), key_of(node)))
            .collect();
        let others = others.iter().map(|(name, key)| (*name, key.as_deref()));
        let warning = name_warning(&agent.label, &key, others);
        Ok((agent.label.clone(), key, warning))
    }

    fn tell_task(ctx: &mut ws::WebsocketContext<Self>, proposal: &str, standing: &TaskStanding) {
        let mut answer = json!(standing);
        answer["type"] = json!("task");
        answer["proposal"] = json!(proposal);
        ctx.text(answer.to_string());
    }

    /// Withdraw a proposal, or send nothing more of a task made of one.
    fn give_up_task(
        &mut self,
        caller: SpeechCaller,
        id: String,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        if self.gate.withdraw(&id) {
            let dropped = NotSent::new("task_given_up", "Dropped. Nothing was sent.");
            return Self::tell_task(ctx, &id, &TaskStanding::NotSent(dropped));
        }
        let receiver = self.app_state.task_receiver.clone();
        let socket = ctx.address();
        // Goes on without this socket, as the sending does: it may ask the signer to
        // take a card off the board.
        actix_web::rt::spawn(async move {
            let standing = receiver.give_up(&caller.pubkey, &id).await;
            socket.do_send(TaskTold { id, standing });
        });
    }

    /// Send the proposal that a signed confirmation is for.
    fn confirm_task(
        &mut self,
        caller: SpeechCaller,
        TaskConfirmation {
            proposal: id,
            signed,
            ..
        }: TaskConfirmation,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        if let Err(why) = Self::may_give_tasks(&caller) {
            return Self::tell_task(ctx, &id, &TaskStanding::NotSent(why));
        }
        let unix = chrono::Utc::now().timestamp().unsigned_abs();
        let confirmed = self.gate.confirm(
            &id,
            &caller.pubkey,
            &signed,
            &self.connection_url,
            (Instant::now(), unix),
        );
        let confirmed = match confirmed {
            Ok(confirmed) => confirmed,
            Err(why) => return Self::tell_task(ctx, &id, &TaskStanding::NotSent(why)),
        };
        if confirmed.again.is_none() {
            Self::tell_task(ctx, &id, &TaskStanding::AwaitingSigner);
        }
        let receiver = self.app_state.task_receiver.clone();
        let socket = ctx.address();
        // Not a future of this socket: its loss does not undo a confirmation.
        actix_web::rt::spawn(async move {
            let (id, standing) = match confirmed.again {
                None => (id, receiver.send(confirmed.task, confirmed.to).await),
                Some(kept) => {
                    let standing = receiver.again(&caller.pubkey, &kept, true).await;
                    (kept, standing)
                }
            };
            socket.do_send(TaskTold { id, standing });
        });
    }

    /// Handle one command frame from a signed-in speaker.
    fn handle_command(
        &mut self,
        caller: SpeechCaller,
        msg: serde_json::Value,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        let msg_type = msg.get("type").and_then(|t| t.as_str());
        match msg_type {
            Some("cancel_tts") => {
                if let Some(service) = self.app_state.speech_service.clone() {
                    ctx.spawn(
                        async move {
                            let _ = service.stop_speech(&caller.pubkey).await;
                        }
                        .into_actor(self),
                    );
                }
            }
            Some("tts") => {
                if let Ok(tts_req) = serde_json::from_value::<TextToSpeechRequest>(
                    msg.get("data").cloned().unwrap_or(msg),
                ) {
                    let app_state = self.app_state.clone();
                    let addr = ctx.address();
                    let fut = async move {
                        if let Err(e) =
                            Self::process_tts_request(app_state, tts_req, &caller.pubkey).await
                        {
                            let error_msg = json!({
                                "type": "error",
                                "message": e
                            });
                            let _ = addr.try_send(ErrorMessage(error_msg.to_string()));
                        }
                    };
                    ctx.spawn(fut.into_actor(self));
                } else {
                    ctx.text(
                        json!({"type": "error", "message": "Invalid TTS request format"})
                            .to_string(),
                    );
                }
            }
            Some("stt") => {
                if let Ok(stt_req) = serde_json::from_value::<STTActionRequest>(msg) {
                    match stt_req.action.as_str() {
                        "start" => {
                            if let Some(speech_service) = &self.app_state.speech_service {
                                use crate::types::speech::TranscriptionOptions;
                                let options = TranscriptionOptions {
                                    language: stt_req.language,
                                    model: stt_req.model,
                                    temperature: None,
                                    stream: true,
                                };

                                let speech_service = speech_service.clone();
                                let addr = ctx.address();
                                let fut = async move {
                                    match speech_service.start_transcription(options, caller).await
                                    {
                                        Ok(_) => {
                                            let msg = json!({
                                                "type": "stt_started",
                                                "message": "Transcription started"
                                            })
                                            .to_string();
                                            let _ = addr.try_send(ErrorMessage(msg));
                                        }
                                        Err(e) => {
                                            let msg = json!({
                                                                "type": "error",
                                                                "message": format!("Failed to start transcription: {}", e)
                                                            }).to_string();
                                            let _ = addr.try_send(ErrorMessage(msg));
                                        }
                                    }
                                };
                                ctx.spawn(fut.into_actor(self));
                            }
                        }
                        "stop" => {
                            if let Some(speech_service) = &self.app_state.speech_service {
                                let speech_service = speech_service.clone();
                                let addr = ctx.address();
                                let fut = async move {
                                    match speech_service.stop_transcription(caller).await {
                                        Ok(_) => {
                                            let msg = json!({
                                                "type": "stt_stopped",
                                                "message": "Transcription stopped"
                                            })
                                            .to_string();
                                            let _ = addr.try_send(ErrorMessage(msg));
                                        }
                                        Err(e) => {
                                            let msg = json!({
                                                                "type": "error",
                                                                "message": format!("Failed to stop transcription: {}", e)
                                                            }).to_string();
                                            let _ = addr.try_send(ErrorMessage(msg));
                                        }
                                    }
                                };
                                ctx.spawn(fut.into_actor(self));
                            }
                        }
                        _ => {
                            ctx.text(
                                json!({"type": "error", "message": "Invalid STT action"})
                                    .to_string(),
                            );
                        }
                    }
                } else {
                    ctx.text(
                        json!({"type": "error", "message": "Invalid STT request format"})
                            .to_string(),
                    );
                }
            }
            Some("set_ptt") => {
                // COM-15 / D6: the PTT-start binding message threads
                // the selected agent's did:nostr onto this socket's
                // AudioRouter session (keyed by the socket id).
                if let Ok(ptt_req) = serde_json::from_value::<SetPttRequest>(msg) {
                    let app_state = self.app_state.clone();
                    let user_id = self.id.clone();
                    let fut = async move {
                        let _ = app_state.audio_router.register_user(&user_id).await;
                        app_state
                            .audio_router
                            .set_ptt_with_target(&user_id, ptt_req.active, ptt_req.actor_did)
                            .await;
                    };
                    ctx.spawn(fut.into_actor(self));
                } else {
                    ctx.text(
                        json!({"type": "error", "message": "Invalid set_ptt request format"})
                            .to_string(),
                    );
                }
            }
            Some("voice_command") => {
                if let Ok(voice_req) = serde_json::from_value::<VoiceCommandRequest>(msg) {
                    // COM-15: a command addressed to a selected
                    // agent's did:nostr takes the GOVERNED voice
                    // path (signed 31402 → /v1/voice-intent → PocketTts
                    // ack). An unbound command, or one with a malformed
                    // DID, is refused with the reason (ADR-2247).
                    let bound_did = voice_req
                        .actor_did
                        .clone()
                        .filter(|d| crate::services::voice_intent_client::is_canonical_did(d));
                    if let Some(actor_did) = bound_did {
                        let app_state = self.app_state.clone();
                        let addr = ctx.address();
                        let text = voice_req.text.clone();
                        // V3: STT confidence + per-session key for
                        // the clarification/repair gate.
                        let confidence = voice_req.confidence;
                        // The client chooses `session_id`, so the
                        // key also names the user.
                        let session_key = format!(
                            "{}:{}",
                            caller.pubkey,
                            voice_req.session_id.as_deref().unwrap_or(&self.id)
                        );
                        let fut = async move {
                            match SpeechSocket::process_governed_voice(
                                app_state.clone(),
                                session_key,
                                text.clone(),
                                actor_did.clone(),
                                confidence,
                                caller,
                            )
                            .await
                            {
                                Ok(GovernedVoiceResult::Dispatched(ack)) => {
                                    let msg = json!({
                                        "type": "voice_response",
                                        "data": {
                                            "text": ack,
                                            "isFinal": true,
                                            "governed": true,
                                            "actorDid": actor_did,
                                            "timestamp": std::time::SystemTime::now()
                                                .duration_since(std::time::UNIX_EPOCH)
                                                .unwrap_or_default()
                                                .as_millis()
                                        }
                                    })
                                    .to_string();
                                    let _ = addr.try_send(ErrorMessage(msg));
                                }
                                Ok(GovernedVoiceResult::Clarified { prompt, slot }) => {
                                    // V3: a clarification turn — the
                                    // command is NOT dispatched; the
                                    // operator is asked to repair.
                                    let msg = json!({
                                        "type": "voice_clarification",
                                        "data": {
                                            "text": prompt,
                                            "slot": slot,
                                            "isFinal": false,
                                            "governed": true,
                                            "actorDid": actor_did,
                                            "timestamp": std::time::SystemTime::now()
                                                .duration_since(std::time::UNIX_EPOCH)
                                                .unwrap_or_default()
                                                .as_millis()
                                        }
                                    })
                                    .to_string();
                                    let _ = addr.try_send(ErrorMessage(msg));
                                }
                                Err(e) => {
                                    // Honest failure: a bound command
                                    // is NEVER re-routed to the
                                    // settings assistant. The client
                                    // is told the governed loop is
                                    // unreachable/unconfigured.
                                    let msg = json!({
                                        "type": "voice_intent_error",
                                        "message": format!("governed voice dispatch failed: {}", e),
                                        "actorDid": actor_did
                                    })
                                    .to_string();
                                    let _ = addr.try_send(ErrorMessage(msg));
                                }
                            }
                        };
                        ctx.spawn(fut.into_actor(self));
                    } else {
                        // Nothing acts on a typed command that names no agent.
                        let message = if voice_req.actor_did.is_some() {
                            "The actorDid is not a valid did:nostr identity, so the command was \
                             not sent."
                        } else {
                            "This command names no agent, so nothing was done. Select an agent \
                             and send it again."
                        };
                        ctx.text(json!({"type": "error", "message": message}).to_string());
                    }
                } else {
                    ctx.text(
                        json!({"type": "error", "message": "Invalid voice command format"})
                            .to_string(),
                    );
                }
            }
            // Whether holding to talk can work here, for a client to say beforehand.
            Some("utterance_status") => {
                let speech = self.app_state.speech_service.clone();
                let tasks = self.app_state.task_receiver.is_set_up();
                ctx.spawn(
                    actix::fut::wrap_future::<_, Self>(async move {
                        let speaks = match speech.as_ref() {
                            Some(speech) => speech.voice().await.url.is_some(),
                            None => false,
                        };
                        json!({
                            "type": "utterance_status",
                            "configured": speech.is_some_and(|s| s.recogniser().is_configured()),
                            "speaks": speaks,
                            "tasks": tasks,
                            "maxSeconds": MAX_UTTERANCE.as_secs()
                        })
                    })
                    .map(|status, _, ctx| ctx.text(status.to_string())),
                );
            }
            Some("speak") => match serde_json::from_value::<SpeakRequest>(msg) {
                Ok(asked) => {
                    if let Some(user) = self.user.clone() {
                        self.speak(user, asked, ctx);
                    }
                }
                Err(_) => ctx
                    .text(json!({"type": "error", "message": "Invalid speak format"}).to_string()),
            },
            Some("speak_stop") => self.stop_speaking(ctx),
            Some("task_propose") => match serde_json::from_value::<TaskProposal>(msg) {
                Ok(asked) => self.propose_task(caller, asked, ctx),
                Err(_) => {
                    ctx.text(json!({"type": "error", "message": "Invalid task format"}).to_string())
                }
            },
            // How the last confirmed task stands, for a client that was away.
            Some("task_last") => {
                let last = self.app_state.task_receiver.last(&caller.pubkey);
                let mut answer = last.map_or_else(|| json!({"state": "none"}), |last| json!(last));
                answer["type"] = json!("task");
                ctx.text(answer.to_string());
            }
            Some("task_confirm") => match serde_json::from_value::<TaskConfirmation>(msg) {
                Ok(asked) => self.confirm_task(caller, asked, ctx),
                Err(_) => {
                    ctx.text(json!({"type": "error", "message": "Invalid task format"}).to_string())
                }
            },
            Some("task_again") => match serde_json::from_value::<TaskAgain>(msg) {
                Ok(asked) => self.propose_again(caller, asked, ctx),
                Err(_) => {
                    ctx.text(json!({"type": "error", "message": "Invalid task format"}).to_string())
                }
            },
            Some("task_cancel") => match serde_json::from_value::<TaskNamed>(msg) {
                Ok(named) => self.give_up_task(caller, named.proposal, ctx),
                Err(_) => {
                    ctx.text(json!({"type": "error", "message": "Invalid task format"}).to_string())
                }
            },
            Some(kind @ ("utterance_start" | "utterance_end" | "utterance_cancel")) => {
                let kind = kind.to_string();
                match serde_json::from_value::<UtteranceRequest>(msg) {
                    Ok(asked) => match kind.as_str() {
                        "utterance_start" => self.start_utterance(caller, asked, ctx),
                        "utterance_end" => self.end_utterance(asked.id, ctx),
                        _ => self.cancel_utterance(asked.id, ctx),
                    },
                    Err(_) => ctx.text(
                        json!({"type": "error", "message": "Invalid utterance format"}).to_string(),
                    ),
                }
            }
            _ => {
                ctx.text(json!({"type": "error", "message": "Unknown message type"}).to_string());
            }
        }
    }

    /// Handle the `authenticate` frame: the graph socket's frame, checked by the
    /// graph socket's own rules ([`ws_auth`]).
    fn handle_authenticate(
        &mut self,
        msg: &serde_json::Value,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        // LAN-local full dev bypass (VISIONCLAW_DEV_MODE=1), WS parity of the
        // REST full bypass. Compiled out of release builds, which additionally
        // refuse to boot when the var is present (ADR-06 §D11, ADR-2039).
        #[cfg(any(debug_assertions, feature = "dev-auth"))]
        {
            if crate::utils::auth::dev_full_bypass_active() {
                let pubkey = crate::utils::auth::DEV_MODE_PUBKEY.to_string();
                info!("[SpeechSocket] dev-mode: VISIONCLAW_DEV_MODE full bypass");
                self.standing.set(None);
                self.sign_in(
                    SocketUser {
                        pubkey,
                        dev_admin: true,
                    },
                    ctx,
                );
                return;
            }
        }

        // Dev-session-token parity with the graph socket's legacy path: only
        // when the handshake marked this connection dev-bypass-eligible.
        #[cfg(any(debug_assertions, feature = "dev-auth"))]
        {
            if msg.get("token").and_then(|t| t.as_str()) == Some("dev-session-token") {
                if !self.dev_bypass_ok {
                    warn!(
                        "[SpeechSocket] dev-auth: rejected dev-session-token — requires DEV_AUTH_LOOPBACK=1 and a loopback peer"
                    );
                    ctx.text(json!({
                        "type": "authenticate_error",
                        "error": "dev-session-token not permitted (requires loopback + DEV_AUTH_LOOPBACK)"
                    }).to_string());
                    return;
                }
                let pubkey = msg
                    .get("pubkey")
                    .and_then(|p| p.as_str())
                    .unwrap_or(crate::utils::auth::DEV_MODE_PUBKEY)
                    .to_string();
                self.standing.set(None);
                self.sign_in(
                    SocketUser {
                        pubkey,
                        dev_admin: true,
                    },
                    ctx,
                );
                return;
            }
        }

        let Some((carrier, credential)) = ws_auth::frame_credential(msg) else {
            ctx.text(
                json!({
                    "type": "authenticate_error",
                    "error": "Authentication requires 'event' (NIP-98) or both 'token' and 'pubkey'"
                })
                .to_string(),
            );
            return;
        };

        let nostr = self.app_state.nostr_service.clone();
        let url = self.connection_url.clone();
        ctx.spawn(
            actix::fut::wrap_future::<_, Self>(async move {
                ws_auth::verify(nostr.as_ref().map(|n| n.get_ref()), &credential, &url).await
            })
            .map(move |verified, act, ctx| match verified {
                Ok(identity) if !identity.access.has_permission(&SPEECH_LEVEL) => {
                    warn!("[SpeechSocket] {} may not use speech", identity.pubkey);
                    ctx.text(
                        json!({
                            "type": "authenticate_error",
                            "error": NOT_PERMITTED
                        })
                        .to_string(),
                    );
                }
                Ok(identity) => {
                    act.standing.set(Some(identity.clone()));
                    let user = SocketUser {
                        pubkey: identity.pubkey,
                        dev_admin: false,
                    };
                    act.sign_in(user, ctx);
                }
                Err(e) => {
                    warn!("[SpeechSocket] {carrier:?} {e}");
                    ctx.text(
                        json!({
                            "type": "authenticate_error",
                            "error": "WebSocket authentication failed"
                        })
                        .to_string(),
                    );
                }
            }),
        );
    }

    fn start_heartbeat(&self, ctx: &mut ws::WebsocketContext<Self>) {
        ctx.run_interval(HEARTBEAT_INTERVAL, |act, ctx| {
            if Instant::now().duration_since(act.heartbeat) > CLIENT_TIMEOUT {
                info!("SpeechSocket client heartbeat failed, disconnecting!");
                ctx.stop();
                return;
            }
            ctx.ping(b"");
        });
    }

    async fn process_tts_request(
        app_state: Arc<AppState>,
        req: TextToSpeechRequest,
        listener: &str,
    ) -> Result<(), String> {
        if let Some(speech_service) = &app_state.speech_service {
            let settings = app_state
                .settings_addr
                .send(GetSettings)
                .await
                .map_err(|e| format!("Settings actor mailbox error: {}", e))?
                .map_err(|e| format!("Failed to get settings: {}", e))?;
            let pocket_tts_config = settings.pocket_tts.as_ref();

            let default_speed = pocket_tts_config
                .and_then(|k| k.default_speed)
                .unwrap_or(1.0);
            let default_stream = pocket_tts_config.and_then(|k| k.stream).unwrap_or(true);

            let options = SpeechOptions {
                voice: req.voice.unwrap_or_default(),
                speed: req.speed.unwrap_or(default_speed),
                stream: req.stream.unwrap_or(default_stream),
                format: "opus".to_string(),
            };

            match speech_service
                .text_to_speech(req.text, options, listener)
                .await
            {
                Ok(_) => Ok(()),
                Err(e) => Err(format!("Failed to process TTS request: {}", e)),
            }
        } else {
            Err("Speech service is not available".to_string())
        }
    }

    /// COM-15 / V1 / D6 (PRD-023 WP-5): the governed voice path. A spoken
    /// command addressed to a selected agent's `did:nostr` is signed into a
    /// kind-31402 and POSTed to agentbox `/v1/voice-intent`; on accepted
    /// dispatch a PocketTts TTS acknowledgement plays and the standing
    /// `CANARY-VC-COM15-PTT` records a live fire. Returns the spoken ack text for
    /// the WS `voice_response`. `Err` lets the caller fall back to the settings
    /// assistant (never the settings assistant when the governed loop succeeds —
    /// the falsification statement's second clause).
    async fn process_voice_intent(
        app_state: Arc<AppState>,
        transcript: String,
        actor_did: String,
        caller: &SpeechCaller,
    ) -> Result<String, String> {
        let client = app_state
            .voice_intent_client
            .as_ref()
            .ok_or_else(|| "governed voice loop unconfigured".to_string())?;

        let accepted = client
            .dispatch(
                &transcript,
                &actor_did,
                &format!("did:nostr:{}", caller.pubkey),
                200,
            )
            .await
            .map_err(|e| e.to_string())?;

        let ack = crate::services::voice_intent_client::ack_sentence(&accepted, &actor_did);

        // COM-15 AC3: speak the acknowledgement over the PocketTts TTS path.
        if let Some(speech_service) = &app_state.speech_service {
            if let Err(e) = speech_service
                .text_to_speech(ack.clone(), SpeechOptions::default(), &caller.pubkey)
                .await
            {
                error!("[SpeechSocket] governed-voice ack TTS failed: {}", e);
            }
        }

        // The full loop carried one utterance end to end → record a live fire on
        // the standing canary (observed traffic, never a synthetic probe).
        let evidence = format!(
            "voice→31402→/v1/voice-intent accepted (event {:?}, verb '{}') → PocketTts ack",
            accepted.event_id, accepted.intent.verb
        );
        if let Err(e) = app_state
            .liveness_harness
            .observe(
                crate::services::liveness_harness::CANARY_COM15_PTT,
                &evidence,
            )
            .await
        {
            error!(
                "[SpeechSocket] failed to record CANARY-VC-COM15-PTT fire: {}",
                e
            );
        }

        Ok(ack)
    }

    /// V3 (PRD-023 WP-10): the confidence gate in front of the governed voice
    /// dispatch. A low-confidence or under-specified spoken command is NOT
    /// dispatched; instead the system speaks a targeted clarification (naming
    /// what it heard and the ambiguous slot), holds a pending clarification for
    /// this session, and merges the operator's next utterance before it will
    /// dispatch. On the adequate/resolved path it delegates to
    /// [`Self::process_voice_intent`] with the (possibly merged) transcript.
    ///
    /// `session_key` scopes the pending-clarification state: the user, and the
    /// client's `session_id` or this socket's id when absent.
    async fn process_governed_voice(
        app_state: Arc<AppState>,
        session_key: String,
        transcript: String,
        actor_did: String,
        confidence: Option<f32>,
        caller: SpeechCaller,
    ) -> Result<GovernedVoiceResult, String> {
        authorise(&caller, VoiceAction::AddressAgent).map_err(|refusal| refusal.to_string())?;

        use crate::services::voice_clarification::{GateOutcome, PendingClarification};

        let gate = app_state.clarification_gate;

        // A repair turn if a clarification is pending for this session; else a
        // fresh evaluation. `take_*` reads-and-clears, so a resolved repair does
        // not leave stale pending state.
        let pending = app_state
            .voice_context_manager
            .take_pending_clarification(&session_key)
            .await
            .and_then(|tok| PendingClarification::from_token(&tok));

        // VC-35-S1-01 (Jev option, off by default): on a repair turn Jev may
        // judge that the reply abandons the pending request, in which case it is
        // evaluated fresh instead of merged; after the gate it may only HOLD a
        // dispatch it judges unclear. Every fallback leaves the gate's own
        // outcome untouched, and Jev can never release a held utterance.
        let jev = visionclaw_jev::hub::global();
        let outcome = match &pending {
            Some(p) => {
                if crate::services::jev_voice::reply_abandons_pending(jev, p, &transcript).await {
                    gate.evaluate(&transcript, confidence)
                } else {
                    gate.merge(p, &transcript, confidence)
                }
            }
            None => gate.evaluate(&transcript, confidence),
        };
        let outcome = crate::services::jev_voice::tighten(jev, outcome).await;

        match outcome {
            GateOutcome::Clarify { prompt, pending } => {
                let slot = pending.slot.slot_name().to_string();
                // Hold the clarification for the next utterance — this is the
                // assignment of the previously-dead pending_clarification field.
                app_state
                    .voice_context_manager
                    .set_pending_clarification(&session_key, Some(pending.to_token()))
                    .await;

                // Speak the clarification over the PocketTts TTS path (the operator
                // hears what was misunderstood, and does not get a dispatch).
                if let Some(speech_service) = &app_state.speech_service {
                    if let Err(e) = speech_service
                        .text_to_speech(prompt.clone(), SpeechOptions::default(), &caller.pubkey)
                        .await
                    {
                        error!("[SpeechSocket] clarification TTS failed: {}", e);
                    }
                }

                // A clarification turn is observed on live traffic → record a
                // fire on the one-shot V3 canary (never a synthetic probe).
                let evidence =
                    format!("low-confidence/ambiguous utterance held for repair (slot {slot})");
                if let Err(e) = app_state
                    .liveness_harness
                    .observe(
                        crate::services::liveness_harness::CANARY_V3_REPAIR,
                        &evidence,
                    )
                    .await
                {
                    error!(
                        "[SpeechSocket] failed to record CANARY-VC-V3-REPAIR fire: {}",
                        e
                    );
                }

                Ok(GovernedVoiceResult::Clarified { prompt, slot })
            }
            GateOutcome::Dispatch { transcript } => {
                let ack =
                    SpeechSocket::process_voice_intent(app_state, transcript, actor_did, &caller)
                        .await?;
                Ok(GovernedVoiceResult::Dispatched(ack))
            }
        }
    }
}

impl Actor for SpeechSocket {
    type Context = ws::WebsocketContext<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        info!("[SpeechSocket] Client connected: {}", self.id);

        self.start_heartbeat(ctx);

        // A socket that never signs in is closed rather than left open.
        ctx.run_later(AUTH_DEADLINE, |act, ctx| {
            if act.user.is_none() {
                warn!("[SpeechSocket] {} closed: not signed in", act.id);
                Self::close(
                    ctx,
                    ws::CloseCode::Policy,
                    &format!("sign in within {} seconds", AUTH_DEADLINE.as_secs()),
                );
            }
        });

        ctx.text(
            json!({
                "type": "connected",
                "message": "Connected to speech service"
            })
            .to_string(),
        );

        // The upgrade itself was signed.
        if let Some(user) = self.user.take() {
            self.sign_in(user, ctx);
        }
    }
}

/// An item from one of the speech service's streams, which carry every user's.
#[derive(Message)]
#[rtype(result = "()")]
struct Streamed<T: 'static>(T);

impl Handler<Streamed<SpeechAudio>> for SpeechSocket {
    type Result = ();

    fn handle(&mut self, Streamed(audio): Streamed<SpeechAudio>, ctx: &mut Self::Context) {
        if self.is_for_our_user(&audio.listener) {
            // A little for the frame itself: the pieces may be tiny.
            let size = audio.bytes.len() + 64;
            if !self.untaken.has_room(size, Untaken::BROADCAST_ROOM) {
                return;
            }
            ctx.binary(audio.bytes);
            if let Some(ping) = self.untaken.sent(size) {
                ctx.ping(&ping);
            }
        }
    }
}

impl Handler<Streamed<Transcript>> for SpeechSocket {
    type Result = ();

    fn handle(&mut self, Streamed(line): Streamed<Transcript>, ctx: &mut Self::Context) {
        if !self.is_for_our_user(&line.speaker.pubkey) {
            return;
        }
        // The service's own lines are not the user's words, so they are not sent as such.
        let message = json!({
            "type": if line.spoken { "transcription" } else { "speech_notice" },
            "data": {
                "text": line.text,
                "isFinal": true,
                "timestamp": std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis()
            }
        });
        ctx.text(message.to_string());
    }
}

/// A fifth of a second of a spoken reply. Tagged text and not a binary frame, for those
/// carry what every socket of the user is sent. Answers with the samples when the client has
/// not read enough of what came before.
#[derive(Message)]
#[rtype(result = "Option<Vec<u8>>")]
struct SpokenPiece {
    id: u64,
    pcm: Vec<u8>,
}

impl Handler<SpokenPiece> for SpeechSocket {
    type Result = Option<Vec<u8>>;

    fn handle(&mut self, piece: SpokenPiece, ctx: &mut Self::Context) -> Self::Result {
        let frame = json!({
            "type": "spoken",
            "id": piece.id,
            "state": "audio",
            "audio": BASE64.encode(&piece.pcm)
        })
        .to_string();
        if !self.untaken.has_room(frame.len(), Untaken::ROOM) {
            return Some(piece.pcm);
        }
        let ping = self.untaken.sent(frame.len());
        ctx.text(frame);
        if let Some(ping) = ping {
            ctx.ping(&ping);
        }
        None
    }
}

/// How a confirmed task went, for the socket that confirmed it.
#[derive(Message)]
#[rtype(result = "()")]
struct TaskTold {
    id: String,
    standing: TaskStanding,
}

impl Handler<TaskTold> for SpeechSocket {
    type Result = ();

    fn handle(&mut self, told: TaskTold, ctx: &mut Self::Context) {
        Self::tell_task(ctx, &told.id, &told.standing);
    }
}

// Message type for error data
struct ErrorMessage(String);

impl Message for ErrorMessage {
    type Result = ();
}

impl Handler<ErrorMessage> for SpeechSocket {
    type Result = ();

    fn handle(&mut self, msg: ErrorMessage, ctx: &mut Self::Context) -> Self::Result {
        ctx.text(msg.0);
    }
}

impl StreamHandler<Result<ws::Message, ws::ProtocolError>> for SpeechSocket {
    fn handle(&mut self, msg: Result<ws::Message, ws::ProtocolError>, ctx: &mut Self::Context) {
        let size = match &msg {
            Ok(ws::Message::Text(t)) => t.len(),
            Ok(ws::Message::Binary(b)) => b.len(),
            Ok(ws::Message::Ping(b) | ws::Message::Pong(b)) => b.len(),
            _ => 0,
        };
        if !self.budget.admit(size, Instant::now()) {
            warn!("[SpeechSocket] {} closed: too many frames", self.id);
            Self::close(ctx, ws::CloseCode::Policy, "too many frames");
            return;
        }
        match msg {
            Ok(ws::Message::Ping(msg)) => {
                self.heartbeat = Instant::now();
                ctx.pong(&msg);
            }
            Ok(ws::Message::Pong(content)) => {
                self.untaken.pong(&content);
                self.heartbeat = Instant::now();
            }
            Ok(ws::Message::Text(text)) => {
                // Handle plain-text heartbeat before JSON parsing
                if text.trim() == "ping" {
                    self.heartbeat = Instant::now();
                    ctx.text("pong");
                    return;
                }
                self.heartbeat = Instant::now();

                match serde_json::from_str::<serde_json::Value>(&text) {
                    Ok(msg) => {
                        let msg_type = msg.get("type").and_then(|t| t.as_str());
                        // `authenticate` is the only frame accepted before this
                        // socket has a verified identity.
                        if msg_type == Some("authenticate") {
                            self.handle_authenticate(&msg, ctx);
                            return;
                        }
                        let Some(user) = self.signed_in(ctx, msg_type.unwrap_or("<untyped>"))
                        else {
                            return;
                        };
                        // Said before anything can turn the frame down: what follows
                        // it was meant for held speech, and must never be taken for
                        // a recording, which may command an agent.
                        if matches!(
                            msg_type,
                            Some("utterance_start" | "utterance_end" | "utterance_cancel")
                        ) {
                            self.holds_to_talk = true;
                        }
                        self.as_speaker(user, ctx, move |act, caller, ctx| {
                            act.handle_command(caller, msg, ctx)
                        });
                    }
                    Err(e) => {
                        ctx.text(
                            json!({"type": "error", "message": format!("Invalid JSON: {}", e)})
                                .to_string(),
                        );
                    }
                }
            }
            Ok(ws::Message::Binary(bin)) => {
                self.heartbeat = Instant::now();
                // Audio from an unsigned socket is dropped here: it is neither
                // transcribed nor kept.
                let Some(user) = self.signed_in(ctx, "audio") else {
                    return;
                };
                // The role is read when an utterance starts and again when it ends,
                // before any of it is used.
                if self.holds_to_talk {
                    self.utterance_audio(&bin, ctx);
                    return;
                }
                self.as_speaker(user, ctx, move |act, caller, ctx| {
                    act.handle_audio(caller, bin.to_vec(), ctx)
                });
            }
            Ok(ws::Message::Close(reason)) => {
                info!("[SpeechSocket] Client disconnected: {}", self.id);
                ctx.close(reason);
                ctx.stop();
            }
            Ok(ws::Message::Continuation(_)) | Ok(ws::Message::Nop) => (),
            // The stream cannot be read past a framing error.
            Err(ws::ProtocolError::Overflow) => {
                Self::close(ctx, ws::CloseCode::Size, "frame too large")
            }
            Err(e) => {
                warn!("[SpeechSocket] {} protocol error: {}", self.id, e);
                Self::close(ctx, ws::CloseCode::Protocol, "protocol error");
            }
        }
    }
}

/// Handler for the `/ws/speech` route.
///
/// The upgrade passes the check every socket passes (`ws_upgrade`). Unlike
/// `/wss`, an upgrade with no credential opens, so that a client can sign in
/// with the `authenticate` frame (ADR-2075); until it does the socket takes in
/// nothing and is sent nothing, and it is closed after [`AUTH_DEADLINE`].
pub async fn speech_socket_handler(
    req: HttpRequest,
    stream: web::Payload,
    app_state: web::Data<AppState>,
) -> Result<HttpResponse, actix_web::Error> {
    let admission = match crate::handlers::socket_flow_handler::ws_upgrade::admit(
        &req,
        app_state.nostr_service.as_ref().map(|n| n.get_ref()),
    )
    .await
    {
        Ok(admission) => admission,
        Err(refused) => return Ok(refused),
    };
    let pubkey = admission.identity.as_ref().map(|i| i.pubkey.clone());

    #[cfg(any(debug_assertions, feature = "dev-auth"))]
    let dev_bypass_ok = crate::utils::auth::dev_bypass_permitted(&req);

    let socket = SpeechSocket::new(
        format!("speech_{}", uuid::Uuid::new_v4()),
        app_state.into_inner(),
        pubkey,
        crate::utils::auth::nip98_request_url(&req),
        admission.standing(),
        #[cfg(any(debug_assertions, feature = "dev-auth"))]
        dev_bypass_ok,
    );

    admission.start(socket, &req, stream).map_err(|e| {
        error!("[SpeechSocket] Failed to start WebSocket: {}", e);
        e
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_budget_counts_frames_and_bytes_and_renews() {
        let start = Instant::now();
        let mut b = FrameBudget::new(start);
        assert!((0..MAX_FRAMES_PER_WINDOW).all(|_| b.admit(1, start)));
        assert!(!b.admit(1, start));
        assert!(b.admit(MAX_BYTES_PER_WINDOW, start + FRAME_WINDOW));
        assert!(!b.admit(1, start + FRAME_WINDOW));
    }

    #[test]
    fn only_the_pong_of_what_was_read_makes_room() {
        let mut u = Untaken::default();
        let mut pings = vec![];
        while u.has_room(16 * 1024, Untaken::ROOM) {
            pings.extend(u.sent(16 * 1024));
        }
        assert_eq!((u.bytes, pings.len()), (Untaken::ROOM, 4));
        // The heartbeat's, an invented one, and one twice.
        u.pong(b"");
        u.pong(&[0; 16]);
        assert_eq!(u.bytes, Untaken::ROOM);
        for _ in 0..2 {
            u.pong(&pings[1]);
            assert_eq!(u.bytes, Untaken::ROOM / 2);
        }
        u.pong(&pings[3]);
        assert_eq!((u.bytes, u.pings.len()), (0, 0));
    }
}
