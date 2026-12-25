//! Speech for one listener: what the headset has said back to its wearer (ADR-2262).
//!
//! It asks the speech service for one short sentence and hands the sound back to the
//! socket that asked, in pieces. The older way (`SpeechService::text_to_speech`) sends to
//! every socket its user has open, a desktop's included, and cannot say which sentence a
//! sound belongs to.
//!
//! The text is the wearer's own business, so neither it nor what the service answers is
//! logged.

use std::time::Duration;

use futures::{Stream, StreamExt};
use log::warn;
use serde_json::json;

use crate::services::integration_config::SpeechVoice;
use crate::services::speech_recogniser::SAMPLE_RATE;

/// Longer than any sentence the headset says, the read-back of a whole utterance included.
pub const MAX_REPLY_CHARS: usize = 600;
/// A fifth of a second of signed 16-bit samples.
const PIECE_BYTES: usize = SAMPLE_RATE / 5 * 2;
/// More than [`MAX_REPLY_CHARS`] take to say: a service that never stops is stopped here.
const MAX_REPLY_BYTES: usize = 90 * SAMPLE_RATE * 2;

/// Why a reply was not spoken, or not to its end. The wearer has read it in any case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Silent {
    NotConfigured,
    BadText,
    Unreachable,
    Unusable,
}

impl Silent {
    /// The stable name of this reason on the wire.
    pub fn code(self) -> &'static str {
        match self {
            Self::NotConfigured => "not_configured",
            Self::BadText => "bad_text",
            Self::Unreachable => "unreachable",
            Self::Unusable => "unusable",
        }
    }
}

/// Ask for `text` as speech and give each piece of it (24 kHz mono, signed 16-bit little
/// endian) to `piece` as it comes. It ends early once `piece` answers `false`.
pub async fn speak(
    http: &reqwest::Client,
    voice: &SpeechVoice,
    text: &str,
    piece: impl AsyncFnMut(Vec<u8>) -> bool,
) -> Result<(), Silent> {
    let url = voice.url.as_deref().ok_or(Silent::NotConfigured)?;
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_REPLY_CHARS {
        return Err(Silent::BadText);
    }
    let response = http
        .post(format!("{url}/v1/audio/speech"))
        .json(&json!({
            "model": "pocket-tts",
            "input": text,
            "voice": voice.voice,
            "response_format": "pcm",
            "speed": 1.0,
            "stream": true
        }))
        .send()
        .await
        .map_err(|e| {
            // Its text would name the address and not the sentence; the kind says enough.
            warn!(
                "[spoken-reply] the speech service {}",
                if e.is_timeout() {
                    "timed out"
                } else {
                    "could not be reached"
                }
            );
            Silent::Unreachable
        })?;
    if !response.status().is_success() {
        warn!(
            "[spoken-reply] the speech service answered {}",
            response.status()
        );
        return Err(Silent::Unusable);
    }
    if !is_raw_sound(&response) {
        warn!("[spoken-reply] the speech service answered with something else than raw sound");
        return Err(Silent::Unusable);
    }
    // Sound at another rate would be played too fast or too slowly.
    let rate = response
        .headers()
        .get("x-sample-rate")
        .and_then(|v| v.to_str().ok());
    if rate.is_some_and(|r| r != SAMPLE_RATE.to_string()) {
        warn!("[spoken-reply] the speech service speaks at another rate than {SAMPLE_RATE}");
        return Err(Silent::Unusable);
    }
    in_pieces(response.bytes_stream(), piece).await
}

/// Whether `response` says that it is what was asked for, samples and nothing else. A web
/// page or an error in JSON would be played as noise, and so would `audio/L16`, whose samples
/// are big endian (RFC 2586).
pub(crate) fn is_raw_sound(response: &reqwest::Response) -> bool {
    let kind = response.headers().get(reqwest::header::CONTENT_TYPE);
    let kind = kind.and_then(|v| v.to_str().ok()).unwrap_or_default();
    let kind = kind.split(';').next().unwrap_or_default().trim();
    [
        "audio/pcm",
        "audio/x-pcm",
        "audio/raw",
        "audio/x-raw",
        "application/octet-stream",
    ]
    .iter()
    .any(|known| known.eq_ignore_ascii_case(kind))
}

/// Cut `sound` into whole samples and pieces of a fifth of a second.
async fn in_pieces<B: AsRef<[u8]>, E>(
    sound: impl Stream<Item = Result<B, E>>,
    mut piece: impl AsyncFnMut(Vec<u8>) -> bool,
) -> Result<(), Silent> {
    let mut sound = std::pin::pin!(sound);
    let mut held: Vec<u8> = Vec::new();
    let mut taken = 0;
    while let Some(bytes) = sound.next().await {
        let bytes = bytes.map_err(|_| {
            warn!("[spoken-reply] the speech service stopped in the middle");
            Silent::Unusable
        })?;
        taken += bytes.as_ref().len();
        if taken > MAX_REPLY_BYTES {
            warn!("[spoken-reply] the speech service did not come to an end");
            return Err(Silent::Unusable);
        }
        held.extend_from_slice(bytes.as_ref());
        while held.len() >= PIECE_BYTES {
            let rest = held.split_off(PIECE_BYTES);
            if !piece(std::mem::replace(&mut held, rest)).await {
                return Ok(());
            }
        }
    }
    held.truncate(held.len() / 2 * 2);
    if taken == 0 {
        return Err(Silent::Unusable);
    }
    if !held.is_empty() {
        piece(held).await;
    }
    Ok(())
}

/// The longest a whole reply may take to arrive.
pub const MAX_REPLY_TIME: Duration = Duration::from_secs(120);

#[cfg(test)]
mod tests {
    use super::*;

    async fn pieces(parts: Vec<Result<Vec<u8>, ()>>) -> (Result<(), Silent>, Vec<Vec<u8>>) {
        let mut got = Vec::new();
        let end = in_pieces(futures::stream::iter(parts), async |p| {
            got.push(p);
            true
        })
        .await;
        (end, got)
    }

    #[tokio::test]
    async fn samples_are_never_cut_in_two_however_the_bytes_come() {
        let sound: Vec<u8> = (0..PIECE_BYTES * 2 + 7).map(|i| i as u8).collect();
        let (end, got) = pieces(sound.chunks(333).map(|c| Ok(c.to_vec())).collect()).await;
        assert_eq!(end, Ok(()));
        assert!(got.iter().all(|p| p.len() % 2 == 0 && !p.is_empty()));
        assert_eq!(got.concat(), sound[..sound.len() - 1]);
        assert_eq!(got.len(), 3);
    }

    #[tokio::test]
    async fn no_sound_a_broken_one_and_an_endless_one_are_failures() {
        assert_eq!(pieces(vec![]).await.0, Err(Silent::Unusable));
        assert_eq!(
            pieces(vec![Ok(vec![0; 4]), Err(())]).await.0,
            Err(Silent::Unusable)
        );
        let endless = vec![Ok(vec![0; PIECE_BYTES]); MAX_REPLY_BYTES / PIECE_BYTES + 2];
        let (end, got) = pieces(endless).await;
        assert_eq!(end, Err(Silent::Unusable));
        assert!(got.len() * PIECE_BYTES <= MAX_REPLY_BYTES);
    }

    #[tokio::test]
    async fn nothing_is_asked_without_an_address_or_with_a_text_nobody_would_say() {
        let http = reqwest::Client::new();
        let voice = |url: Option<&str>| SpeechVoice {
            url: url.map(str::to_string),
            voice: "v".into(),
        };
        let say = async |url, text: &str| speak(&http, &voice(url), text, async |_| true).await;
        assert_eq!(say(None, "Hello.").await, Err(Silent::NotConfigured));
        // Nothing listens there: were it asked, the reason would be another.
        let nobody = Some("http://127.0.0.1:1");
        assert_eq!(say(nobody, "  ").await, Err(Silent::BadText));
        let long = "a".repeat(MAX_REPLY_CHARS + 1);
        assert_eq!(say(nobody, &long).await, Err(Silent::BadText));
        assert_eq!(say(nobody, "Hello.").await, Err(Silent::Unreachable));
    }
    /// Against the services of a deployment, with made-up sentences:
    /// `VISIONCLAW_TTS_URL=… VISIONCLAW_TTS_VOICE=… VISIONCLAW_ASR_URL=…
    /// cargo test --lib a_real_service -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "needs a real speech service and a real recogniser"]
    async fn a_real_service_says_what_a_real_recogniser_understands() {
        use crate::services::integration_config::{
            process_env, speech_recogniser_url, speech_voice,
        };
        use crate::services::speech_recogniser::{Patience, Recogniser};
        let voice = speech_voice(process_env, None);
        let ear = Recogniser::new(speech_recogniser_url(process_env), Patience::default());
        for text in [
            "Going to the violet gate.",
            "Ask Mira to summarise the garden notes.",
            "Send it.",
            "Yes, send it.",
            "Cancel.",
        ] {
            let begun = std::time::Instant::now();
            let mut first = None;
            let mut sound = Vec::new();
            speak(&reqwest::Client::new(), &voice, text, async |p| {
                first.get_or_insert(begun.elapsed());
                sound.extend(p);
                true
            })
            .await
            .unwrap();
            let seconds = sound.len() as f32 / 2.0 / SAMPLE_RATE as f32;
            println!("{text}: first piece after {first:?}, {seconds:.1} s of sound");
            println!("  understood: {:?}", ear.words(&sound).await);
            // As it is when a control is held: a little quiet before and after.
            let quiet = vec![0; SAMPLE_RATE];
            let held = [quiet.clone(), sound, quiet].concat();
            println!("  as held:    {:?}", ear.words(&held).await);
        }
    }
}
