//! The streaming speech recogniser behind a held utterance on `/ws/speech`
//! (ADR-2262).
//!
//! It speaks the MessagePack-over-WebSocket protocol Codescape's push-to-talk
//! speaks (`codescape-server/src/voice/asr.rs`), so one recogniser serves both:
//!
//! * to it: `Audio{pcm}` (24 kHz mono `f32`, 80 ms a frame) and `Marker{id}`;
//! * from it: `Ready`, `Word{text}`, `Step{…}`, `Marker{id}`, `Error{message}`.
//!
//! A `Marker` comes back once everything sent before it has been recognised and
//! half a second more has been received, hence the silence sent after it.
//!
//! The recogniser takes one stream at a time. An utterance is therefore sent
//! only when it is complete: nobody holds the recogniser by holding a button,
//! and one that is cancelled never leaves this server.
//!
//! Nothing said, and nothing the recogniser answers, is logged or kept.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::{SinkExt, StreamExt};
use log::{info, warn};
use serde::{Deserialize, Serialize};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{protocol::WebSocketConfig, Message},
};

/// Samples a second, of the client's audio and of the recogniser's.
pub const SAMPLE_RATE: usize = 24_000;
/// The longest utterance taken.
pub const MAX_UTTERANCE: Duration = Duration::from_secs(12);
/// [`MAX_UTTERANCE`] as signed 16-bit samples.
pub const MAX_UTTERANCE_BYTES: usize = MAX_UTTERANCE.as_secs() as usize * SAMPLE_RATE * 2;
/// What one user may begin in each [`RATE_WINDOW`], over all their sockets.
pub const MAX_PER_WINDOW: usize = 20;
pub const RATE_WINDOW: Duration = Duration::from_secs(60);

/// 80 ms, the recogniser's own step.
const FRAME_SAMPLES: usize = 1920;
/// Silence after the marker: more than the half second it waits for.
const FLUSH_FRAMES: usize = 8;
const MARKER: i64 = 1;
/// Shorter than any word.
const MIN_SAMPLES: usize = SAMPLE_RATE / 5;
/// Below this peak the microphone gave nothing: a recogniser guesses at silence.
const MIN_PEAK: f32 = 0.004;
/// Longer than anybody says in [`MAX_UTTERANCE`].
const MAX_TEXT_CHARS: usize = 400;
const BUSY_RETRY: Duration = Duration::from_millis(250);

/// Why an utterance came to nothing. The wearer is shown [`Self::message`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unheard {
    NotConfigured,
    Unreachable,
    Slow,
    Busy,
    Unusable,
    Nothing,
    StillWorking,
    TooMany,
    TooLong,
    BadFormat,
}

impl Unheard {
    /// The stable name of this reason on the wire.
    pub fn code(self) -> &'static str {
        match self {
            Self::NotConfigured => "not_configured",
            Self::Unreachable => "unreachable",
            Self::Slow => "slow",
            Self::Busy => "busy",
            Self::Unusable => "unusable",
            Self::Nothing => "nothing_heard",
            Self::StillWorking => "still_working",
            Self::TooMany => "too_many",
            Self::TooLong => "too_long",
            Self::BadFormat => "bad_format",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::NotConfigured => "This server has no speech recogniser.",
            Self::Unreachable => "The server's speech recogniser cannot be reached.",
            Self::Slow => "The speech recogniser did not answer in time.",
            Self::Busy => "The speech recogniser is busy. Try again in a moment.",
            Self::Unusable => "The speech recogniser gave no usable answer.",
            Self::Nothing => "Nothing was heard.",
            Self::StillWorking => "Your last request is still being worked on.",
            Self::TooMany => "Too many requests. Wait a minute and try again.",
            Self::TooLong => "That was too long, so it was not used.",
            Self::BadFormat => "This server does not take that kind of audio.",
        }
    }
}

/// How long each part of a recognition may take.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    pub connect: Duration,
    /// From the end of the utterance to its words, retries included.
    pub answer: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(3),
            answer: Duration::from_secs(10),
        }
    }
}

#[derive(Default)]
struct UserUse {
    active: bool,
    begun: VecDeque<Instant>,
}

type Users = Arc<Mutex<HashMap<String, UserUse>>>;

/// One user's right to one utterance, from its start until it is answered or
/// dropped.
#[derive(Debug)]
pub struct Permit {
    users: Users,
    user: String,
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut users = self.users.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(u) = users.get_mut(&self.user) {
            u.active = false;
        }
    }
}

impl std::fmt::Debug for UserUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} in the last window", self.begun.len())
    }
}

/// The recogniser the operator configured, if any, and what each user may ask
/// of it.
#[derive(Clone)]
pub struct Recogniser {
    url: Option<String>,
    patience: Patience,
    users: Users,
}

impl Recogniser {
    /// `url` is `ws://` or `wss://`; anything else counts as not configured.
    pub fn new(url: Option<String>, patience: Patience) -> Self {
        let url = url.filter(|u| {
            let ok = url::Url::parse(u).is_ok_and(|u| matches!(u.scheme(), "ws" | "wss"));
            if !ok {
                // The value is not repeated: it may hold a credential.
                warn!("[Recogniser] the configured address is not a ws:// or wss:// URL; ignored");
            }
            ok
        });
        if url.is_none() {
            info!("[Recogniser] none configured (VISIONCLAW_ASR_URL); held speech is refused");
        }
        Self {
            url,
            patience,
            users: Users::default(),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.url.is_some()
    }

    /// Let `user` begin an utterance, or say why not. One at a time, and
    /// [`MAX_PER_WINDOW`] in each [`RATE_WINDOW`], however many sockets they have.
    pub fn begin(&self, user: &str, now: Instant) -> Result<Permit, Unheard> {
        if !self.is_configured() {
            return Err(Unheard::NotConfigured);
        }
        let mut users = self.users.lock().unwrap_or_else(|e| e.into_inner());
        for u in users.values_mut() {
            while u
                .begun
                .front()
                .is_some_and(|t| now.duration_since(*t) >= RATE_WINDOW)
            {
                u.begun.pop_front();
            }
        }
        users.retain(|_, u| u.active || !u.begun.is_empty());
        let u = users.entry(user.to_string()).or_default();
        if u.active {
            return Err(Unheard::StillWorking);
        }
        if u.begun.len() >= MAX_PER_WINDOW {
            return Err(Unheard::TooMany);
        }
        u.begun.push_back(now);
        u.active = true;
        Ok(Permit {
            users: self.users.clone(),
            user: user.to_string(),
        })
    }

    /// The words in `pcm`, signed 16-bit little-endian mono at [`SAMPLE_RATE`].
    pub async fn words(&self, pcm: &[u8]) -> Result<String, Unheard> {
        let url = self.url.as_deref().ok_or(Unheard::NotConfigured)?;
        if pcm.len() > MAX_UTTERANCE_BYTES {
            return Err(Unheard::TooLong);
        }
        let samples: Vec<f32> = pcm
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0)
            .collect();
        let peak = samples.iter().fold(0.0f32, |p, s| p.max(s.abs()));
        if samples.len() < MIN_SAMPLES || peak < MIN_PEAK {
            return Err(Unheard::Nothing);
        }

        let begun = Instant::now();
        let mut was_busy = false;
        let answer = tokio::time::timeout(self.patience.answer, async {
            loop {
                match self.ask(url, &samples).await {
                    Err(Unheard::Busy) => {
                        was_busy = true;
                        tokio::time::sleep(BUSY_RETRY).await;
                    }
                    other => return other,
                }
            }
        })
        .await
        .unwrap_or(Err(if was_busy {
            Unheard::Busy
        } else {
            Unheard::Slow
        }));
        let (seconds, ms) = (
            samples.len() as f32 / SAMPLE_RATE as f32,
            begun.elapsed().as_millis(),
        );
        match &answer {
            Ok(_) => info!("[Recogniser] {seconds:.1} s of speech answered in {ms} ms"),
            Err(why) => warn!(
                "[Recogniser] {seconds:.1} s of speech: {} after {ms} ms",
                why.code()
            ),
        }
        answer
    }

    /// One connection, one utterance.
    async fn ask(&self, url: &str, samples: &[f32]) -> Result<String, Unheard> {
        let config = WebSocketConfig {
            max_message_size: Some(256 * 1024),
            max_frame_size: Some(256 * 1024),
            ..Default::default()
        };
        let dial = connect_async_with_config(url, Some(config), true);
        let (ws, _) = tokio::time::timeout(self.patience.connect, dial)
            .await
            .map_err(|_| Unheard::Unreachable)?
            .map_err(|_| Unheard::Unreachable)?;
        let (mut to, mut from) = ws.split();

        // It says so when it is ready, and before that keeps nothing.
        loop {
            match next_event(&mut from).await? {
                Event::Ready => break,
                Event::Error { message } => return Err(refusal(&message)),
                _ => {}
            }
        }

        let send = async {
            let silence = [0.0f32; FRAME_SAMPLES];
            let speech = samples.chunks(FRAME_SAMPLES).map(|pcm| Said::Audio { pcm });
            let flush = std::iter::repeat_n(Said::Audio { pcm: &silence }, FLUSH_FRAMES);
            for said in speech.chain([Said::Marker { id: MARKER }]).chain(flush) {
                let bytes = rmp_serde::to_vec_named(&said).map_err(|_| Unheard::Unusable)?;
                // A refusal closes the connection while audio is still going out. The
                // reading side knows why, so it, not this, decides what happened.
                if to.send(Message::Binary(bytes)).await.is_err() {
                    break;
                }
            }
            Ok(())
        };
        let read = async {
            let mut words = Words::default();
            loop {
                match next_event(&mut from).await? {
                    Event::Word { text } => words.push(text)?,
                    Event::Marker { id } if id == MARKER => return words.finish(),
                    Event::Error { message } => return Err(refusal(&message)),
                    _ => {}
                }
            }
        };
        let ((), text) = futures::future::try_join(send, read).await?;
        let _ = tokio::time::timeout(Duration::from_millis(200), to.close()).await;
        Ok(text)
    }
}

#[derive(Serialize, Clone, Copy)]
#[serde(tag = "type")]
enum Said<'a> {
    Audio { pcm: &'a [f32] },
    Marker { id: i64 },
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum Event {
    Ready,
    Word {
        text: String,
    },
    Marker {
        id: i64,
    },
    Error {
        #[serde(default)]
        message: String,
    },
    /// `Step`, and whatever a later version adds.
    #[serde(other)]
    Other,
}

async fn next_event<S>(from: &mut S) -> Result<Event, Unheard>
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    loop {
        match from.next().await {
            Some(Ok(Message::Binary(b))) => {
                return rmp_serde::from_slice(&b).map_err(|_| Unheard::Unusable)
            }
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            // Text is not this protocol, and an end before the marker is no answer.
            Some(Ok(_)) | Some(Err(_)) | None => return Err(Unheard::Unusable),
        }
    }
}

/// What an `Error` means. Its text is the recogniser's own and is not logged.
fn refusal(message: &str) -> Unheard {
    if message.contains("another stream") {
        Unheard::Busy
    } else {
        Unheard::Unusable
    }
}

/// Puts an utterance together from `Word` messages. Current recognisers send one
/// whole word in each and leave the spaces to the client; earlier ones sent
/// pieces of text that carry their own spaces and may split a word.
#[derive(Default)]
struct Words {
    parts: Vec<String>,
    chars: usize,
}

impl Words {
    fn push(&mut self, text: String) -> Result<(), Unheard> {
        self.chars += text.chars().count() + 1;
        if self.chars > MAX_TEXT_CHARS {
            return Err(Unheard::Unusable);
        }
        self.parts.push(text);
        Ok(())
    }

    fn finish(self) -> Result<String, Unheard> {
        let spaced = self.parts.iter().any(|p| p.contains(char::is_whitespace));
        let text = self.parts.join(if spaced { "" } else { " " });
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text
            .chars()
            .any(|c| c.is_control() || c == char::REPLACEMENT_CHARACTER)
        {
            return Err(Unheard::Unusable);
        }
        if !text.chars().any(char::is_alphanumeric) {
            return Err(Unheard::Nothing);
        }
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::net::TcpListener;

    /// What the stand-in does once it has been sent a marker.
    #[derive(Clone)]
    enum Acts {
        Says(Vec<&'static str>),
        /// Refuses this many streams as in use, then says "help".
        BusyFor(usize),
        /// Is ready, takes the audio, and never answers.
        Silent,
        /// Never says it is ready.
        NotReady,
        /// Sends these bytes in place of an answer.
        Raw(Message),
        Fails,
        Hangs,
    }

    #[derive(Default)]
    struct Got {
        samples: AtomicUsize,
        streams: AtomicUsize,
    }

    async fn stand_in(acts: Acts) -> (String, Arc<Got>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/api/asr-streaming", listener.local_addr().unwrap());
        let got = Arc::new(Got::default());
        let seen = got.clone();
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                let nth = seen.streams.fetch_add(1, Ordering::SeqCst);
                tokio::spawn(serve(sock, acts.clone(), nth, seen.clone()));
            }
        });
        (url, got)
    }

    fn pack(v: Value) -> Message {
        Message::Binary(rmp_serde::to_vec_named(&v).unwrap())
    }

    /// As the real one, it leaves the closing to the client.
    async fn serve(sock: tokio::net::TcpStream, acts: Acts, nth: usize, got: Arc<Got>) {
        if matches!(acts, Acts::Hangs) {
            tokio::time::sleep(Duration::from_secs(60)).await;
            return;
        }
        let Ok(mut ws) = tokio_tungstenite::accept_async(sock).await else {
            return;
        };
        if matches!(acts, Acts::NotReady) {
            tokio::time::sleep(Duration::from_secs(60)).await;
            return;
        }
        let _ = ws.send(pack(json!({"type": "Ready"}))).await;
        let mut marker = None;
        let mut after = 0;
        while let Some(Ok(Message::Binary(b))) = ws.next().await {
            let v: Value = rmp_serde::from_slice(&b).unwrap();
            if v["type"] == "Marker" {
                marker = Some(v["id"].clone());
                continue;
            }
            let pcm = v["pcm"].as_array().unwrap();
            assert!(!pcm.is_empty() && pcm.len() <= FRAME_SAMPLES);
            if let Acts::BusyFor(n) = acts {
                if nth < n {
                    let no = json!({"type": "Error", "message": "ASR is serving another stream"});
                    let _ = ws.send(pack(no)).await;
                    return drain(ws).await;
                }
            }
            if marker.is_none() {
                got.samples.fetch_add(pcm.len(), Ordering::SeqCst);
                let _ = ws
                    .send(pack(
                        json!({"type": "Step", "step_idx": 1, "prs": [0, 0, 0.0]}),
                    ))
                    .await;
                continue;
            }
            after += pcm.len();
            if after < SAMPLE_RATE / 2 {
                continue;
            }
            let words = match &acts {
                Acts::Says(words) => words.clone(),
                Acts::BusyFor(_) => vec!["help"],
                Acts::Raw(m) => {
                    let _ = ws.send(m.clone()).await;
                    return drain(ws).await;
                }
                Acts::Fails => {
                    let no = json!({"type": "Error", "message": "ASR inference failed"});
                    let _ = ws.send(pack(no)).await;
                    return drain(ws).await;
                }
                _ => continue,
            };
            for w in words {
                let _ = ws
                    .send(pack(json!({"type": "Word", "text": w, "start_time": 0.0})))
                    .await;
            }
            let _ = ws.send(pack(json!({"type": "Marker", "id": marker}))).await;
            return drain(ws).await;
        }
    }

    async fn drain(mut ws: tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>) {
        while let Some(Ok(_)) = ws.next().await {}
    }

    fn speech(seconds: f32) -> Vec<u8> {
        (0..(seconds * SAMPLE_RATE as f32) as usize)
            .flat_map(|i| (((i as f32 * 0.05).sin() * 8000.0) as i16).to_le_bytes())
            .collect()
    }

    fn quick() -> Patience {
        Patience {
            connect: Duration::from_millis(400),
            answer: Duration::from_millis(1500),
        }
    }

    async fn heard(acts: Acts) -> Result<String, Unheard> {
        let (url, _) = stand_in(acts).await;
        Recogniser::new(Some(url), quick())
            .words(&speech(1.0))
            .await
    }

    #[tokio::test]
    async fn whole_words_and_older_fragments_both_read_as_a_sentence() {
        let whole = heard(Acts::Says(vec!["Find", "ion", "traps."])).await;
        assert_eq!(whole.unwrap(), "Find ion traps.");
        let pieces = heard(Acts::Says(vec!["Find", " vis", "ion", " traps", "."])).await;
        assert_eq!(pieces.unwrap(), "Find vision traps.");
    }

    #[tokio::test]
    async fn every_sample_is_sent_once() {
        let (url, got) = stand_in(Acts::Says(vec!["help"])).await;
        let r = Recogniser::new(Some(url), quick());
        r.words(&speech(1.03)).await.unwrap();
        assert_eq!(got.samples.load(Ordering::SeqCst), 24_720);
    }

    #[tokio::test]
    async fn a_busy_recogniser_is_tried_again_and_then_given_up() {
        assert_eq!(heard(Acts::BusyFor(2)).await.unwrap(), "help");
        assert_eq!(heard(Acts::BusyFor(999)).await, Err(Unheard::Busy));
    }

    #[tokio::test]
    async fn a_recogniser_that_does_not_answer_is_not_waited_for() {
        let begun = Instant::now();
        assert_eq!(heard(Acts::Silent).await, Err(Unheard::Slow));
        assert_eq!(heard(Acts::NotReady).await, Err(Unheard::Slow));
        assert_eq!(heard(Acts::Hangs).await, Err(Unheard::Unreachable));
        assert!(begun.elapsed() < Duration::from_secs(6));
        let nobody = Recogniser::new(Some("ws://127.0.0.1:1/asr".into()), quick());
        assert_eq!(nobody.words(&speech(1.0)).await, Err(Unheard::Unreachable));
    }

    #[tokio::test]
    async fn rubbish_is_not_passed_on() {
        for raw in [
            Message::Binary(vec![0xC1, 0xFF, 0x00]),
            Message::Binary(rmp_serde::to_vec(&json!([1, 2, 3])).unwrap()),
            Message::Text("{\"type\":\"Word\",\"text\":\"help\"}".into()),
            Message::Close(None),
        ] {
            assert_eq!(heard(Acts::Raw(raw)).await, Err(Unheard::Unusable));
        }
        // A message of a size the protocol never needs is not read into memory, even
        // one of a kind that would otherwise be passed over.
        let vast = json!({"type": "Step", "junk": "x".repeat(300 * 1024)});
        assert_eq!(heard(Acts::Raw(pack(vast))).await, Err(Unheard::Unusable));
        assert_eq!(heard(Acts::Fails).await, Err(Unheard::Unusable));
        let endless = vec!["word"; 200];
        assert_eq!(heard(Acts::Says(endless)).await, Err(Unheard::Unusable));
        let control = vec!["help\u{1b}[2J"];
        assert_eq!(heard(Acts::Says(control)).await, Err(Unheard::Unusable));
        assert_eq!(heard(Acts::Says(vec![])).await, Err(Unheard::Nothing));
        assert_eq!(heard(Acts::Says(vec!["."])).await, Err(Unheard::Nothing));
    }

    #[tokio::test]
    async fn a_redirect_is_not_followed() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (elsewhere, got) = stand_in(Acts::Says(vec!["help"])).await;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let _ = sock.read(&mut [0; 2048]).await;
            let to = format!("HTTP/1.1 302 Found\r\nLocation: {elsewhere}\r\n\r\n");
            let _ = sock.write_all(to.as_bytes()).await;
        });
        let r = Recogniser::new(Some(url), quick());
        assert_eq!(r.words(&speech(1.0)).await, Err(Unheard::Unreachable));
        assert_eq!(got.streams.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn silence_and_too_much_are_never_sent() {
        let (url, got) = stand_in(Acts::Says(vec!["help"])).await;
        let r = Recogniser::new(Some(url), quick());
        assert_eq!(r.words(&vec![0; 48_000]).await, Err(Unheard::Nothing));
        assert_eq!(r.words(&speech(0.1)).await, Err(Unheard::Nothing));
        assert_eq!(r.words(&speech(12.1)).await, Err(Unheard::TooLong));
        assert_eq!(got.streams.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn no_address_or_one_of_another_kind_is_not_configured() {
        for url in [
            None,
            Some("https://speech.example/v1".to_string()),
            Some("nonsense".into()),
        ] {
            let r = Recogniser::new(url, quick());
            assert!(!r.is_configured());
            assert_eq!(
                r.begin("a", Instant::now()).unwrap_err(),
                Unheard::NotConfigured
            );
            assert_eq!(r.words(&speech(1.0)).await, Err(Unheard::NotConfigured));
        }
    }

    #[test]
    fn each_user_has_one_at_a_time_and_a_number_a_minute() {
        let r = Recogniser::new(Some("ws://127.0.0.1:1/asr".into()), quick());
        let t = Instant::now();
        let mine = r.begin("a", t).unwrap();
        assert_eq!(r.begin("a", t).unwrap_err(), Unheard::StillWorking);
        // Somebody else is not held up by it.
        drop(r.begin("b", t).unwrap());
        drop(mine);
        for _ in 1..MAX_PER_WINDOW {
            drop(r.begin("a", t).unwrap());
        }
        assert_eq!(r.begin("a", t).unwrap_err(), Unheard::TooMany);
        drop(r.begin("b", t).unwrap());
        drop(r.begin("a", t + RATE_WINDOW).unwrap());
        // Users who have gone quiet are forgotten.
        drop(r.begin("c", t + RATE_WINDOW * 3).unwrap());
        assert_eq!(r.users.lock().unwrap().len(), 1);
    }

    /// A trial of a real recogniser, for whoever sets one up:
    /// `VISIONCLAW_ASR_URL=ws://… VOICE_TRIAL_WAVS=a.wav:b.wav cargo test … -- --ignored
    /// a_real_recogniser --nocapture`. The files are 24 kHz mono 16-bit WAV.
    #[tokio::test]
    #[ignore = "needs a running recogniser"]
    async fn a_real_recogniser_hears_the_files_it_is_given() {
        let url = std::env::var("VISIONCLAW_ASR_URL").expect("VISIONCLAW_ASR_URL");
        let files = std::env::var("VOICE_TRIAL_WAVS").expect("VOICE_TRIAL_WAVS");
        let recogniser = Recogniser::new(Some(url), Patience::default());
        for file in files.split(':') {
            let wav = std::fs::read(file).expect("the file can be read");
            let at = wav.windows(4).position(|w| w == b"data").expect("a WAV") + 8;
            let asked = Instant::now();
            let heard = recogniser.words(&wav[at..]).await;
            println!("{file}: {:?} in {:?}", heard, asked.elapsed());
        }
    }
}
