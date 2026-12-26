//! The socket that carries held speech to the VisionClaw server (ADR-2262).
//!
//! It is `/ws/speech` of the server the graph comes from, opened as the graph's
//! socket is: the same [`Dialler`] judges the certificate, and the same key signs the
//! upgrade. Without encryption it is used only on a home network, judged by the address
//! that was reached and before the upgrade is written. There the upgrade is not signed:
//! the headset asks the open socket for a challenge and signs that, so that whoever sees the
//! answer can use it on no other connection. Its audio is 24 kHz mono, signed 16-bit, made
//! here from what the microphone gives.
//!
//! The other way go short sentences to be spoken to this wearer, whose sound comes back in
//! pieces under the number of the sentence.
//!
//! Audio belongs to one utterance. Once that is cancelled or over, what of it has not
//! been written to the socket is dropped. Nothing said or heard is logged.

// gdext's #[godot_api] expands to closures returning its own CallError
// (176 bytes); that generated code is outside this crate's control.
#![allow(clippy::result_large_err)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

use crate::liveness::ReadProgress;
use crate::runtime::runtime;
use crate::secure::{Address, Dialler, Problem, ProblemKind};
use crate::signer::NostrSigner;
use crate::transport::{
    address_to_sign, connect_ws, signed_answer, signed_upgrade_request, WsConn,
};

/// Samples a second on the wire.
pub const WIRE_RATE: u32 = 24_000;
/// Audio goes out in pieces of 200 ms. The server closes a socket that sends more than
/// 200 frames in ten seconds, and the microphone is read up to 90 times a second.
const CHUNK_BYTES: usize = WIRE_RATE as usize / 5 * 2;
/// The server pings every 5 s; a socket silent this long is gone.
const SILENT_FOR: Duration = Duration::from_secs(20);
/// The server closes a socket that has not signed in for this long.
const SIGN_IN_WITHIN: Duration = Duration::from_secs(10);
/// Longer than the server ever answers with.
const MAX_TEXT: usize = 4096;
/// A piece of a spoken reply, a fifth of a second, is about 13,000 letters long.
const MAX_SPOKEN_TEXT: usize = 32_768;
/// No utterance: ids begin at 1.
const NONE: u64 = 0;

/// What the server says, and what becomes of the socket.
#[derive(Debug, Clone, PartialEq)]
pub enum LinkEvent {
    /// Signed in; whether the server has a recogniser.
    Ready {
        configured: bool,
        /// And whether it can speak.
        speaks: bool,
        /// And whether it knows of tasks for agents.
        tasks: bool,
    },
    /// The state of utterance `id`: `listening`, `recognising`, `heard`, `failed` or
    /// `cancelled`. `text` is what was heard, or why nothing was.
    Utterance {
        id: u64,
        state: String,
        text: String,
    },
    /// Sound of the reply `id`; without any, it is over.
    Spoken {
        id: u64,
        samples: Vec<f32>,
    },
    /// About a task for an agent.
    Task(TaskAnswer),
    /// The server refused a request outright (the role was taken away, say).
    Refused(String),
    /// No connection could be made.
    Failed(Problem),
    Closed,
}

/// What the server says of a task: `state` is `proposed`, `not_sent`, `awaiting_signer`,
/// `sent`, `kept` or `none`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TaskAnswer {
    /// The number the request was made under; 0 for an answer about a proposal.
    pub id: u64,
    pub state: String,
    pub proposal: String,
    pub agent: String,
    /// The agent's public key.
    pub key: String,
    /// What is odd about the agent's name, or empty.
    pub warning: String,
    pub text: String,
    /// The kept task that a new card is for, or empty.
    pub again: String,
    /// The board and the column it would go to.
    pub board: String,
    pub column: String,
    pub code: String,
    pub message: String,
}

/// The card that is confirmed, as it stands before the wearer.
#[derive(Debug, Clone, Default)]
pub struct ShownTask {
    pub proposal: String,
    /// The number under which the wearer chose the agent, 0 on a card for a kept task.
    pub node: u32,
    pub key: String,
    pub agent: String,
    pub text: String,
    pub board: String,
    pub column: String,
}

enum Say {
    Start(u64),
    Audio(u64, Vec<u8>),
    End(u64),
    Cancel(u64),
    Speak(u64, String),
    SpeakStop(u64),
    Propose {
        id: u64,
        agent: u32,
        text: String,
    },
    /// The proposal and what is signed for it.
    Confirm(String, Value),
    ProposeAgain(u64, String),
    /// A frame that names a proposal, or none.
    AboutTask(&'static str, String),
}

type Inbox = Arc<Mutex<VecDeque<LinkEvent>>>;

/// One connection. Dropping it closes the socket.
pub struct Link {
    task: tokio::task::JoinHandle<()>,
    say: mpsc::UnboundedSender<Say>,
    /// Who confirms tasks, and the address that a confirmation names.
    signer: Option<(NostrSigner, String)>,
    inbox: Inbox,
    /// The utterance whose audio may still be written.
    live: Arc<AtomicU64>,
    next: u64,
    /// The reply that is wanted, and [`NONE`] once it is not.
    speaking: u64,
    replies: u64,
    proposals: u64,
    /// The utterance of which the server has not yet said that all has come.
    on_the_way: u64,
    resampler: Option<Resampler>,
    /// Audio of the open utterance that does not yet make a whole chunk.
    pending: Vec<u8>,
}

impl Drop for Link {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Link {
    /// Dial `url` (`ws://` or `wss://…/ws/speech`), signed with `secret_hex`.
    pub fn open(dialler: Dialler, url: String, secret_hex: String) -> Self {
        let inbox = Inbox::default();
        let live = Arc::new(AtomicU64::new(NONE));
        let (say, said) = mpsc::unbounded_channel();
        let signer = NostrSigner::from_secret_hex(&secret_hex).ok();
        let signer = signer.zip(address_to_sign(&url));
        let task = runtime().spawn(pump(
            dialler,
            url,
            secret_hex,
            inbox.clone(),
            said,
            live.clone(),
        ));
        Self {
            task,
            say,
            signer,
            inbox,
            live,
            next: NONE,
            speaking: NONE,
            replies: NONE,
            proposals: NONE,
            on_the_way: NONE,
            resampler: None,
            pending: Vec::new(),
        }
    }

    pub fn events(&mut self) -> Vec<LinkEvent> {
        let events: Vec<LinkEvent> = {
            let mut inbox = self.inbox.lock().unwrap_or_else(|e| e.into_inner());
            inbox.drain(..).collect()
        };
        // Sound that was on its way when it was stopped is not wanted any more.
        let speaking = self.speaking;
        let events: Vec<LinkEvent> = events
            .into_iter()
            .filter(|e| !matches!(e, LinkEvent::Spoken { id, .. } if *id != speaking))
            .collect();
        for event in &events {
            if let LinkEvent::Utterance { id, state, .. } = event {
                if *id != self.on_the_way {
                    continue;
                }
                match state.as_str() {
                    // What the server answers comes after all that was written before it.
                    "recognising" | "heard" | "cancelled" => self.on_the_way = NONE,
                    // It wants no more of this one, and answers the cancel.
                    "failed" => self.cancel(),
                    _ => {}
                }
            }
        }
        events
    }

    /// Whether speech is still going out although the control was let go. True until the
    /// server answers: what is written to the socket may wait on a slow line for seconds.
    pub fn sending(&self) -> bool {
        self.on_the_way != NONE && self.resampler.is_none() && !self.task.is_finished()
    }

    /// Have `text` spoken, in place of what is being spoken.
    pub fn speak(&mut self, text: String) {
        self.replies += 1;
        self.speaking = self.replies;
        let _ = self.say.send(Say::Speak(self.speaking, text));
    }

    /// Hear no more of the reply being spoken.
    pub fn hush(&mut self) {
        let id = std::mem::replace(&mut self.speaking, NONE);
        if id != NONE {
            let _ = self.say.send(Say::SpeakStop(id));
        }
    }

    /// Ask for a task to be proposed. It starts nothing. Returns its number.
    pub fn propose(&mut self, agent: u32, text: String) -> u64 {
        self.proposals += 1;
        let id = self.proposals;
        let _ = self.say.send(Say::Propose { id, agent, text });
        id
    }

    /// Send the task that this card shows, signed over all of it. The server compares it with
    /// what it was asked for.
    pub fn confirm(&mut self, card: &ShownTask) {
        let Some((signer, address)) = &self.signer else {
            return;
        };
        let node = card.node.to_string();
        let shown = [
            ["proposal", &card.proposal],
            ["node", &node],
            ["agent", &card.key],
            ["agent-name", &card.agent],
            ["text", &card.text],
            ["board", &card.board],
            ["column", &card.column],
        ];
        let signed = signer.task_confirmation(address, &shown);
        let _ = self.say.send(Say::Confirm(card.proposal.clone(), signed));
    }

    /// Withdraw the proposal, or send nothing more of the task made of it.
    pub fn withdraw(&mut self, proposal: String) {
        let _ = self.say.send(Say::AboutTask("task_cancel", proposal));
    }

    /// Ask for a new card of a task that is signed and was not accepted. Returns its number.
    pub fn propose_again(&mut self, proposal: String) -> u64 {
        self.proposals += 1;
        let _ = self.say.send(Say::ProposeAgain(self.proposals, proposal));
        self.proposals
    }

    /// Ask how the last confirmed task stands.
    pub fn last_task(&mut self) {
        let _ = self.say.send(Say::AboutTask("task_last", String::new()));
    }

    /// Begin an utterance of a microphone that gives `rate` samples a second. Returns
    /// its id.
    pub fn start(&mut self, rate: u32) -> u64 {
        self.cancel();
        self.next += 1;
        self.resampler = Some(Resampler::new(rate));
        self.live.store(self.next, Ordering::SeqCst);
        self.on_the_way = self.next;
        let _ = self.say.send(Say::Start(self.next));
        self.next
    }

    /// Mono samples of the open utterance; without one they are dropped.
    pub fn push(&mut self, samples: &[f32]) {
        let id = self.live.load(Ordering::SeqCst);
        if let (true, Some(r)) = (id != NONE, self.resampler.as_mut()) {
            self.pending.extend(r.push(samples));
            while self.pending.len() >= CHUNK_BYTES {
                let rest = self.pending.split_off(CHUNK_BYTES);
                let chunk = std::mem::replace(&mut self.pending, rest);
                let _ = self.say.send(Say::Audio(id, chunk));
            }
        }
    }

    /// The control was let go: have what was said recognised.
    pub fn finish(&mut self) {
        if self.resampler.take().is_some() {
            // Still live: what is queued is part of it.
            let id = self.live.load(Ordering::SeqCst);
            if !self.pending.is_empty() {
                let rest = std::mem::take(&mut self.pending);
                let _ = self.say.send(Say::Audio(id, rest));
            }
            let _ = self.say.send(Say::End(id));
        }
    }

    /// Drop the utterance, whether being said or being recognised.
    pub fn cancel(&mut self) {
        self.resampler = None;
        self.pending = Vec::new();
        let id = self.live.swap(NONE, Ordering::SeqCst);
        if id != NONE {
            let _ = self.say.send(Say::Cancel(id));
        }
    }
}

async fn pump(
    dialler: Dialler,
    url: String,
    secret_hex: String,
    inbox: Inbox,
    mut said: mpsc::UnboundedReceiver<Say>,
    live: Arc<AtomicU64>,
) {
    let tell = |event: LinkEvent| {
        inbox
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(event);
    };
    let Ok(address) = Address::parse(&url) else {
        tell(LinkEvent::Closed);
        return;
    };
    let seen_by_others = !address.secure && !address.is_loopback();
    let signed_with = if seen_by_others { "" } else { &secret_hex };
    let Ok(request) = signed_upgrade_request(&url, signed_with) else {
        tell(LinkEvent::Closed);
        return;
    };
    let dialler = dialler.plain_at_home_only();
    let mut ws = match connect_ws(&dialler, request, ReadProgress::new(Instant::now())).await {
        Ok((ws, _)) => ws,
        Err(problem) => {
            tell(LinkEvent::Failed(problem));
            return;
        }
    };
    if seen_by_others {
        let signing_in = sign_in(&mut ws, &url, &secret_hex);
        let said = match tokio::time::timeout(SIGN_IN_WITHIN, signing_in).await {
            Ok(Ok(())) => None,
            Ok(Err(event)) => Some(event),
            Err(_) => Some(LinkEvent::Closed),
        };
        if let Some(event) = said {
            tell(match event {
                LinkEvent::Failed(p) => LinkEvent::Failed(Problem {
                    authority: address.authority(),
                    ..p
                }),
                other => other,
            });
            return;
        }
    }
    let (mut sink, mut stream) = ws.split();
    let write = async {
        let status = json!({"type": "utterance_status"}).to_string();
        let mut next = Some(Message::Text(status));
        loop {
            if let Some(message) = next.take() {
                if sink.send(message).await.is_err() {
                    return;
                }
            }
            let Some(say) = said.recv().await else {
                return;
            };
            next = message_for(say, live.load(Ordering::SeqCst));
        }
    };
    let read = async {
        while let Ok(Some(Ok(message))) = tokio::time::timeout(SILENT_FOR, stream.next()).await {
            if let Message::Text(text) = message {
                if let Some(event) = read_frame(&text) {
                    tell(event);
                }
            }
        }
    };
    tokio::select! { () = write => {}, () = read => {} }
    tell(LinkEvent::Closed);
}

/// Sign in on the open socket with an answer to its own challenge, or say why not.
async fn sign_in(ws: &mut WsConn, url: &str, secret_hex: &str) -> Result<(), LinkEvent> {
    let lost = |_| LinkEvent::Closed;
    let ask = json!({"type": "challenge"}).to_string();
    ws.send(Message::Text(ask)).await.map_err(lost)?;
    let mut answered = false;
    while let Some(Ok(message)) = ws.next().await {
        let Message::Text(text) = message else {
            continue;
        };
        let v: Value = serde_json::from_str(&text).unwrap_or_default();
        match v["type"].as_str() {
            Some("challenge") if !answered => {
                let mut challenge = [0; 32];
                let given = v["challenge"].as_str().unwrap_or_default();
                hex::decode_to_slice(given, &mut challenge).map_err(|_| LinkEvent::Closed)?;
                let answer =
                    signed_answer(url, secret_hex, &challenge).map_err(|_| LinkEvent::Closed)?;
                ws.send(Message::Text(answer)).await.map_err(lost)?;
                answered = true;
            }
            Some("authenticate_success") if answered => return Ok(()),
            Some("authenticate_error") => {
                let mut problem = Problem::new(ProblemKind::SignInRefused, "", "");
                problem.status = Some(403);
                return Err(LinkEvent::Failed(problem));
            }
            // A server from before this wants a signature first, which would be good for more
            // than this connection.
            Some("error") if !answered => {
                return Err(LinkEvent::Failed(Problem::new(
                    ProblemKind::OldServer,
                    "",
                    "",
                )));
            }
            _ => {}
        }
    }
    Err(LinkEvent::Closed)
}

/// What goes on the wire for `say` while `live` is the utterance that still counts.
fn message_for(say: Say, live: u64) -> Option<Message> {
    let text = |kind: &str, id: u64| {
        let v = json!({
            "type": kind, "id": id, "format": "pcm_s16le", "sampleRate": WIRE_RATE
        });
        Some(Message::Text(v.to_string()))
    };
    match say {
        Say::Start(id) if id == live => text("utterance_start", id),
        Say::Audio(id, pcm) if id == live => Some(Message::Binary(pcm)),
        Say::End(id) if id == live => text("utterance_end", id),
        Say::Cancel(id) => text("utterance_cancel", id),
        Say::Speak(id, words) => Some(Message::Text(
            json!({"type": "speak", "id": id, "text": words}).to_string(),
        )),
        Say::SpeakStop(id) => Some(Message::Text(
            json!({"type": "speak_stop", "id": id}).to_string(),
        )),
        Say::Propose { id, agent, text } => Some(Message::Text(
            json!({"type": "task_propose", "id": id, "agent": agent, "text": text}).to_string(),
        )),
        Say::Confirm(proposal, signed) => Some(Message::Text(
            json!({"type": "task_confirm", "proposal": proposal, "signed": signed}).to_string(),
        )),
        Say::ProposeAgain(id, proposal) => Some(Message::Text(
            json!({"type": "task_again", "id": id, "proposal": proposal}).to_string(),
        )),
        Say::AboutTask(kind, proposal) => {
            let mut frame = json!({"type": kind});
            if !proposal.is_empty() {
                frame["proposal"] = proposal.into();
            }
            Some(Message::Text(frame.to_string()))
        }
        _ => None,
    }
}

/// The event in a text frame, or `None` for the many that are not about held speech.
fn read_frame(text: &str) -> Option<LinkEvent> {
    if text.len() > MAX_SPOKEN_TEXT {
        return None;
    }
    let v: Value = serde_json::from_str(text).ok()?;
    if v["type"] == "spoken" {
        return Some(LinkEvent::Spoken {
            id: v["id"].as_u64()?,
            samples: match v["audio"].as_str() {
                Some(audio) => pcm_samples(&BASE64.decode(audio).ok()?)?,
                None => Vec::new(),
            },
        });
    }
    if text.len() > MAX_TEXT {
        return None;
    }
    let clean = |v: &Value| {
        let line = v.as_str().unwrap_or_default();
        line.chars().filter(|c| !c.is_control()).collect::<String>()
    };
    let line = |key: &str| clean(&v[key]);
    match v["type"].as_str()? {
        "utterance_status" => Some(LinkEvent::Ready {
            configured: v["configured"].as_bool()?,
            // An older server does not say, and does not.
            speaks: v["speaks"].as_bool().unwrap_or(false),
            tasks: v["tasks"].as_bool().unwrap_or(false),
        }),
        "utterance" => {
            let state = line("state");
            let text = line(if state == "failed" { "message" } else { "text" });
            Some(LinkEvent::Utterance {
                id: v["id"].as_u64()?,
                state,
                text,
            })
        }
        "task" => Some(LinkEvent::Task(TaskAnswer {
            id: v["id"].as_u64().unwrap_or(NONE),
            state: line("state"),
            proposal: line("proposal"),
            agent: line("agent"),
            key: line("key"),
            warning: line("warning"),
            text: line("text"),
            again: line("again"),
            board: clean(&v["to"]["board"]),
            column: clean(&v["to"]["column"]),
            code: line("code"),
            message: line("message"),
        })),
        "error" => Some(LinkEvent::Refused(line("message"))),
        _ => None,
    }
}

/// Signed 16-bit samples as Godot plays them; `None` for no whole number of them, or none.
fn pcm_samples(pcm: &[u8]) -> Option<Vec<f32>> {
    (!pcm.is_empty() && pcm.len().is_multiple_of(2)).then(|| {
        pcm.chunks_exact(2)
            .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0)
            .collect()
    })
}

/// Microphone samples to wire samples: a windowed-sinc low-pass filter, its kernel
/// worked out once for each of [`PHASES`] places between two input samples.
struct Resampler {
    /// Input samples for each output sample.
    step: f64,
    half: usize,
    kernels: Vec<Vec<f32>>,
    /// Input not yet done with, and where in it the next output sample lies.
    held: Vec<f32>,
    at: f64,
}

const PHASES: usize = 64;

impl Resampler {
    fn new(rate: u32) -> Self {
        let step = f64::from(rate.max(1)) / f64::from(WIRE_RATE);
        // Below half the lower rate, with room for the filter's slope.
        let cutoff = 0.92 / step.max(1.0);
        let half = (12.0 / cutoff).ceil() as usize;
        let kernels = (0..PHASES)
            .map(|p| {
                let phase = p as f64 / PHASES as f64;
                let kernel: Vec<f64> = (0..2 * half)
                    .map(|i| {
                        let t = i as f64 - (half as f64 - 1.0) - phase;
                        let x = std::f64::consts::PI * t;
                        let sinc = if t.abs() < 1e-9 {
                            cutoff
                        } else {
                            (x * cutoff).sin() / x
                        };
                        sinc * (0.5 + 0.5 * (x / half as f64).cos())
                    })
                    .collect();
                let gain: f64 = kernel.iter().sum();
                kernel.iter().map(|k| (k / gain) as f32).collect()
            })
            .collect();
        Self {
            step,
            half,
            kernels,
            held: vec![0.0; half - 1],
            at: (half - 1) as f64,
        }
    }

    fn push(&mut self, samples: &[f32]) -> Vec<u8> {
        self.held
            .extend(samples.iter().map(|s| if s.is_finite() { *s } else { 0.0 }));
        let mut out = Vec::new();
        loop {
            let place = (self.at * PHASES as f64).round() as usize;
            let (whole, phase) = (place / PHASES, place % PHASES);
            if whole + self.half >= self.held.len() {
                break;
            }
            let window = &self.held[whole + 1 - self.half..=whole + self.half];
            let sum: f32 = window
                .iter()
                .zip(&self.kernels[phase])
                .map(|(s, k)| s * k)
                .sum();
            let s = (sum.clamp(-1.0, 1.0) * 32767.0) as i16;
            out.extend_from_slice(&s.to_le_bytes());
            self.at += self.step;
        }
        let done = (self.at as usize)
            .saturating_sub(self.half)
            .min(self.held.len());
        self.held.drain(..done);
        self.at -= done as f64;
        out
    }
}

#[cfg(not(test))]
mod glue {
    use super::*;
    use godot::prelude::*;

    /// The connection for held speech, for `voice_control.gd`.
    #[derive(GodotClass)]
    #[class(no_init, base=RefCounted)]
    pub struct VoiceLink {
        link: Option<Link>,
    }

    #[godot_api]
    impl VoiceLink {
        #[func]
        fn create() -> Gd<Self> {
            Gd::from_object(Self { link: None })
        }

        /// Connect to `url`, in place of any connection there was. `false` without a key
        /// to sign with: the server lets nobody speak unsigned.
        #[func]
        fn open(&mut self, url: GString, secret_hex: GString) -> bool {
            self.link = None;
            let secret = secret_hex.to_string();
            if secret.trim().is_empty() {
                return false;
            }
            let dialler = Dialler::shared().clone();
            self.link = Some(Link::open(dialler, url.to_string(), secret));
            true
        }

        #[func]
        fn close(&mut self) {
            self.link = None;
        }

        #[func]
        fn start(&mut self, rate: f64) -> i64 {
            self.link
                .as_mut()
                .map_or(0, |l| l.start(rate.round() as u32) as i64)
        }

        /// Stereo frames, as Godot's microphone gives them.
        #[func]
        fn push(&mut self, frames: PackedVector2Array) {
            if let Some(link) = self.link.as_mut() {
                let mono: Vec<f32> = frames
                    .as_slice()
                    .iter()
                    .map(|f| (f.x + f.y) / 2.0)
                    .collect();
                link.push(&mono);
            }
        }

        #[func]
        fn finish(&mut self) {
            if let Some(link) = self.link.as_mut() {
                link.finish();
            }
        }

        #[func]
        fn cancel(&mut self) {
            if let Some(link) = self.link.as_mut() {
                link.cancel();
            }
        }

        /// Have a sentence spoken to this wearer; the sound comes with `poll`.
        #[func]
        fn speak(&mut self, text: GString) {
            if let Some(link) = self.link.as_mut() {
                link.speak(text.to_string());
            }
        }

        #[func]
        fn hush(&mut self) {
            if let Some(link) = self.link.as_mut() {
                link.hush();
            }
        }

        /// Ask for a task to be proposed; its number.
        #[func]
        fn propose(&mut self, agent: i64, text: GString) -> i64 {
            self.link
                .as_mut()
                .map_or(0, |l| l.propose(agent as u32, text.to_string()) as i64)
        }

        #[func]
        fn confirm(&mut self, proposal: GString, node: i64, key: GString, shown: Dictionary) {
            let of = |name: &str| shown.get(name).map(|v| v.to_string()).unwrap_or_default();
            if let Some(link) = self.link.as_mut() {
                link.confirm(&ShownTask {
                    proposal: proposal.to_string(),
                    node: node as u32,
                    key: key.to_string(),
                    agent: of("agent"),
                    text: of("text"),
                    board: of("board"),
                    column: of("column"),
                });
            }
        }

        #[func]
        fn withdraw(&mut self, proposal: GString) {
            if let Some(link) = self.link.as_mut() {
                link.withdraw(proposal.to_string());
            }
        }

        #[func]
        fn propose_again(&mut self, proposal: GString) -> i64 {
            self.link
                .as_mut()
                .map_or(0, |l| l.propose_again(proposal.to_string()) as i64)
        }

        #[func]
        fn last_task(&mut self) {
            if let Some(link) = self.link.as_mut() {
                link.last_task();
            }
        }

        /// Whether speech is still on its way to the server after the control was let go.
        #[func]
        fn sending(&self) -> bool {
            self.link.as_ref().is_some_and(Link::sending)
        }

        /// What has happened since the last call: `{kind: "ready", configured,
        /// speaks, tasks}`, `{kind: "utterance", id, state, text}`, `{kind: "spoken", frames}` with the
        /// next 24 kHz sound of the reply, or none when it is over, `{kind: "task", …}` with
        /// the fields of [`TaskAnswer`], `{kind: "refused", text}`,
        /// `{kind: "failed", problem}` with the problem as JSON, or `{kind: "closed"}`.
        #[func]
        fn poll(&mut self) -> Array<Dictionary> {
            let events = self.link.as_mut().map(Link::events).unwrap_or_default();
            events
                .into_iter()
                .map(|e| match e {
                    LinkEvent::Ready { configured, speaks, tasks } => {
                        dict! {"kind": "ready", "configured": configured, "speaks": speaks, "tasks": tasks}
                    }
                    LinkEvent::Spoken { samples, .. } => {
                        let frames: PackedVector2Array =
                            samples.iter().map(|s| Vector2::splat(*s)).collect();
                        dict! {"kind": "spoken", "frames": frames}
                    }
                    LinkEvent::Utterance { id, state, text } => {
                        dict! {"kind": "utterance", "id": id as i64, "state": state, "text": text}
                    }
                    LinkEvent::Task(t) => dict! {
                        "kind": "task", "id": t.id as i64, "state": t.state,
                        "proposal": t.proposal, "agent": t.agent, "key": t.key, "text": t.text,
                        "warning": t.warning,
                        "again": t.again,
                        "board": t.board, "column": t.column,
                        "code": t.code, "message": t.message,
                    },
                    LinkEvent::Refused(text) => dict! {"kind": "refused", "text": text},
                    LinkEvent::Failed(p) => dict! {"kind": "failed", "problem": p.to_json()},
                    LinkEvent::Closed => dict! {"kind": "closed"},
                })
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a plain server on loopback is sent by a link that takes it to be at `peer`, and
    /// how the link ends.
    fn sent_to(host: &str, peer: Option<&str>) -> (usize, Option<LinkEvent>) {
        use tokio::io::AsyncReadExt;
        let listener = runtime()
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut dialler = Dialler::shared().clone();
        dialler.peer_as = Some(peer.map(|p| p.parse().unwrap()));
        let url = format!("ws://{host}:{port}/ws/speech");
        let mut link = Link::open(dialler, url, "01".repeat(32));
        link.start(48_000);
        link.push(&tone(440.0, 48_000, 1.0));
        link.finish();
        let mut got = [0; 4096];
        let sent = runtime().block_on(async {
            let (mut tcp, _) = listener.accept().await.unwrap();
            tokio::time::timeout(Duration::from_secs(10), tcp.read(&mut got))
                .await
                .unwrap()
                .unwrap_or(0)
        });
        let begun = Instant::now();
        let mut said = link.events().pop();
        while said.is_none() && begun.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
            said = link.events().pop();
        }
        (sent, said)
    }

    #[test]
    fn nothing_goes_unencrypted_to_an_address_outside() {
        for peer in [
            Some("203.0.113.7:80"),
            Some("100.64.0.1:80"),
            Some("[2606:4700::1111]:80"),
            Some("[::ffff:8.8.8.8]:80"),
            None,
        ] {
            let (sent, said) = sent_to("localhost", peer);
            assert_eq!(sent, 0, "{peer:?}: neither the sign-in nor sound");
            let Some(LinkEvent::Failed(p)) = said else {
                panic!("{peer:?}: {said:?}");
            };
            assert_eq!(p.kind, crate::secure::ProblemKind::Exposed);
        }
        for peer in [
            "127.0.0.1:80",
            "172.17.0.2:80",
            "[fe80::1]:80",
            "[::ffff:10.0.0.7]:80",
        ] {
            let (sent, _) = sent_to("[::ffff:127.0.0.1]", Some(peer));
            assert!(sent > 0, "{peer}");
        }
    }

    /// Each connection is judged by what that one reached.
    #[test]
    fn a_name_that_moves_outside_is_refused_from_then_on() {
        let name = "[::ffff:127.0.0.1]";
        assert!(sent_to(name, Some("192.168.0.2:80")).0 > 0);
        assert_eq!(sent_to(name, Some("203.0.113.7:80")).0, 0);
        assert!(sent_to(name, Some("192.168.0.2:80")).0 > 0);
    }

    /// To this device the headset signs its upgrade and warns of nobody, so `localhost` must be
    /// this device by the address it reached and not by its name.
    #[test]
    fn localhost_that_leads_to_another_machine_is_sent_nothing() {
        for peer in ["192.168.0.2:80", "[fe80::1]:80", "203.0.113.7:80"] {
            assert_eq!(sent_to("localhost", Some(peer)).0, 0, "{peer}");
        }
        for peer in ["127.0.0.1:80", "[::1]:80", "[::ffff:127.0.0.1]:80"] {
            assert!(sent_to("localhost", Some(peer)).0 > 0, "{peer}");
        }
    }

    fn samples(pcm: &[u8]) -> Vec<f32> {
        pcm.chunks_exact(2)
            .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32767.0)
            .collect()
    }

    fn tone(hz: f32, rate: u32, seconds: f32) -> Vec<f32> {
        (0..(rate as f32 * seconds) as usize)
            .map(|i| (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin() * 0.5)
            .collect()
    }

    fn loudness(s: &[f32]) -> f32 {
        let middle = &s[s.len() / 4..s.len() * 3 / 4];
        (middle.iter().map(|x| x * x).sum::<f32>() / middle.len() as f32).sqrt()
    }

    #[test]
    fn speech_keeps_its_length_and_level_at_every_microphone_rate() {
        for rate in [16_000, 24_000, 44_100, 48_000] {
            let mut r = Resampler::new(rate);
            let mut out = Vec::new();
            // As frames come: pieces of uneven length.
            for piece in tone(1000.0, rate, 1.0).chunks(733) {
                out.extend(samples(&r.push(piece)));
            }
            assert!(out.len().abs_diff(24_000) < 60, "{rate}: {}", out.len());
            assert!((loudness(&out) - 0.3535).abs() < 0.01, "{rate}: level");
            assert!(r.held.len() < 2000, "{rate}: keeps {}", r.held.len());
        }
    }

    #[test]
    fn what_the_wire_cannot_carry_is_filtered_and_not_folded_back() {
        let mut r = Resampler::new(48_000);
        let out = samples(&r.push(&tone(17_000.0, 48_000, 0.5)));
        assert!(loudness(&out) < 0.01, "{}", loudness(&out));
        let mut r = Resampler::new(48_000);
        assert!(samples(&r.push(&[f32::NAN; 4800]))
            .iter()
            .all(|s| *s == 0.0));
    }

    #[test]
    fn only_the_utterance_that_counts_is_written() {
        let audio = |id| message_for(Say::Audio(id, vec![0, 0]), 2);
        assert_eq!(audio(1), None);
        assert_eq!(audio(2), Some(Message::Binary(vec![0, 0])));
        assert_eq!(message_for(Say::Start(1), 2), None);
        assert_eq!(message_for(Say::End(1), NONE), None);
        // The server must hear of a cancel whatever came after it.
        assert!(message_for(Say::Cancel(1), NONE).is_some());
    }

    #[test]
    fn a_spoken_reply_is_read_piece_by_piece_and_nothing_else_may_be_so_long() {
        let piece = |id: u64, pcm: &[u8]| {
            read_frame(
                &json!({"type": "spoken", "id": id, "state": "audio", "audio": BASE64.encode(pcm)})
                    .to_string(),
            )
        };
        let samples = vec![0.5, -1.0];
        assert_eq!(
            piece(4, &[0, 0x40, 0, 0x80]),
            Some(LinkEvent::Spoken { id: 4, samples })
        );
        // The longest the server sends.
        assert!(piece(4, &[0; WIRE_RATE as usize / 5 * 2]).is_some());
        assert_eq!(piece(4, &[0; 3]), None);
        assert_eq!(piece(4, &[]), None);
        for state in ["end", "failed"] {
            assert_eq!(
                read_frame(&json!({"type": "spoken", "id": 4, "state": state}).to_string()),
                Some(LinkEvent::Spoken {
                    id: 4,
                    samples: Vec::new()
                })
            );
        }
        let ready = |v: Value| read_frame(&v.to_string());
        let status = |speaks| {
            Some(LinkEvent::Ready {
                configured: true,
                speaks,
                tasks: speaks,
            })
        };
        assert_eq!(
            ready(
                json!({"type": "utterance_status", "configured": true, "speaks": true, "tasks": true})
            ),
            status(true)
        );
        assert_eq!(
            ready(json!({"type": "utterance_status", "configured": true})),
            status(false)
        );
    }

    /// The server sends no more of a reply than a few seconds before the answer to a ping.
    #[test]
    fn a_ping_after_sound_is_answered_though_nobody_speaks_or_listens() {
        runtime().block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("ws://{}/ws/speech", listener.local_addr().unwrap());
            let link = Link::open(Dialler::shared().clone(), url, "11".repeat(32));
            let (tcp, _) = listener.accept().await.unwrap();
            let mut server = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let sound = BASE64.encode(vec![0; WIRE_RATE as usize / 5 * 2]);
            let sound = json!({"type": "spoken", "id": 1, "state": "audio", "audio": sound});
            for ping in [vec![1; 16], vec![2; 16]] {
                for _ in 0..5 {
                    let piece = Message::Text(sound.to_string());
                    server.send(piece).await.unwrap();
                }
                server.send(Message::Ping(ping.clone())).await.unwrap();
                let answered = async {
                    while let Some(Ok(message)) = server.next().await {
                        if message == Message::Pong(ping.clone()) {
                            return true;
                        }
                    }
                    false
                };
                let answered = tokio::time::timeout(Duration::from_secs(5), answered).await;
                assert_eq!(answered, Ok(true));
            }
            drop(link);
        });
    }

    #[test]
    fn a_task_is_asked_for_and_confirmed_in_frames_of_its_own() {
        let frame = |say| match message_for(say, NONE) {
            Some(Message::Text(t)) => serde_json::from_str::<Value>(&t).unwrap(),
            other => panic!("{other:?}"),
        };
        let text = "tidy the notes".to_string();
        assert_eq!(
            frame(Say::Propose {
                id: 2,
                agent: 9,
                text
            }),
            json!({"type": "task_propose", "id": 2, "agent": 9, "text": "tidy the notes"})
        );
        assert_eq!(
            frame(Say::ProposeAgain(3, "p".into())),
            json!({"type": "task_again", "id": 3, "proposal": "p"})
        );
        assert_eq!(
            frame(Say::AboutTask("task_last", String::new())),
            json!({"type": "task_last"})
        );
        let shown = json!({"type": "task", "id": 2, "state": "proposed", "proposal": "p",
            "agent": "Mira", "text": "tidy the notes", "seconds": 60, "warning": "It looks odd.",
            "to": {"board": "Work", "column": "Mira"}});
        assert_eq!(
            read_frame(&shown.to_string()),
            Some(LinkEvent::Task(TaskAnswer {
                id: 2,
                state: "proposed".into(),
                proposal: "p".into(),
                agent: "Mira".into(),
                text: "tidy the notes".into(),
                warning: "It looks odd.".into(),
                board: "Work".into(),
                column: "Mira".into(),
                ..Default::default()
            }))
        );
    }

    #[test]
    fn a_confirmation_is_signed_over_all_that_the_card_shows() {
        let secret = "11".repeat(32);
        let mut link = Link::open(
            Dialler::shared().clone(),
            "ws://127.0.0.1:9/ws/speech".into(),
            secret.clone(),
        );
        let (say, mut said) = mpsc::unbounded_channel();
        link.say = say;
        link.confirm(&ShownTask {
            proposal: "p".into(),
            node: 9,
            key: "k".into(),
            agent: "Mira".into(),
            text: "tidy the notes".into(),
            board: "Work".into(),
            column: "To do".into(),
        });
        let Some(Message::Text(frame)) = message_for(said.try_recv().unwrap(), NONE) else {
            panic!("nothing was sent");
        };
        let mut frame: Value = serde_json::from_str(&frame).unwrap();
        let signed: nostr::Event = serde_json::from_value(frame["signed"].take()).unwrap();
        assert_eq!(
            frame,
            json!({"type": "task_confirm", "proposal": "p", "signed": null})
        );
        signed.verify().unwrap();
        let signer = NostrSigner::from_secret_hex(&secret).unwrap();
        assert_eq!(
            signed.pubkey.to_hex(),
            crate::ports::Signer::pubkey_hex(&signer)
        );
        // In the order in which the server compares them.
        assert_eq!(
            json!(signed.tags),
            json!([
                ["u", "http://127.0.0.1:9/ws/speech"],
                ["proposal", "p"],
                ["node", "9"],
                ["agent", "k"],
                ["agent-name", "Mira"],
                ["text", "tidy the notes"],
                ["board", "Work"],
                ["column", "To do"]
            ])
        );
    }

    #[test]
    fn sound_of_a_reply_that_was_stopped_or_replaced_is_dropped() {
        let (say, mut said) = mpsc::unbounded_channel();
        let mut link = Link {
            task: runtime().spawn(std::future::pending()),
            say,
            signer: None,
            inbox: Inbox::default(),
            live: Arc::default(),
            next: NONE,
            speaking: NONE,
            replies: NONE,
            proposals: NONE,
            on_the_way: NONE,
            resampler: None,
            pending: Vec::new(),
        };
        let sound = |id| LinkEvent::Spoken {
            id,
            samples: vec![0.1],
        };
        let arrive = |link: &Link, id| link.inbox.lock().unwrap().push_back(sound(id));
        link.speak("One.".into());
        arrive(&link, 1);
        assert_eq!(link.events(), [sound(1)]);
        link.speak("Two.".into());
        arrive(&link, 1);
        arrive(&link, 2);
        assert_eq!(link.events(), [sound(2)]);
        link.hush();
        link.hush();
        arrive(&link, 2);
        assert_eq!(link.events(), []);
        let mut sent = Vec::new();
        while let Ok(say) = said.try_recv() {
            sent.push(message_for(say, NONE).unwrap().to_string());
        }
        assert_eq!(sent.len(), 3, "one stop is enough: {sent:?}");
        assert!(sent[1].contains("Two.") && sent[2].contains("speak_stop"));
    }

    #[test]
    fn frames_that_are_not_about_held_speech_are_passed_over() {
        for text in [
            "",
            "not json",
            "[]",
            r#"{"type":"connected"}"#,
            r#"{"type":"transcription","data":{"text":"go to x"}}"#,
            r#"{"type":"speech_notice","data":{"text":"help"}}"#,
            r#"{"type":"utterance","state":"heard","text":"help"}"#,
            r#"{"type":"utterance_status"}"#,
        ] {
            assert_eq!(read_frame(text), None, "{text}");
        }
        let long =
            json!({"type": "utterance", "id": 1, "state": "heard", "text": "a".repeat(5000)});
        assert_eq!(read_frame(&long.to_string()), None);
        assert_eq!(
            read_frame(r#"{"type":"utterance","id":3,"state":"heard","text":"go\u001b to x"}"#),
            Some(LinkEvent::Utterance {
                id: 3,
                state: "heard".into(),
                text: "go to x".into()
            })
        );
    }
}
