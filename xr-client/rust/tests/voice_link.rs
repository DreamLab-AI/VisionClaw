//! Held speech over a real socket (ADR-2262): the headset's end against a small server
//! on loopback that notes what it is sent.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

use visionclaw_xr_gdext::runtime::runtime;
use visionclaw_xr_gdext::secure::Dialler;
use visionclaw_xr_gdext::voice_link::{Link, LinkEvent};

const KEY: &str = "0101010101010101010101010101010101010101010101010101010101010101";

#[derive(Default)]
struct Got {
    path: String,
    protocol: String,
    /// `start 1`, `audio`, `end 1`, `cancel 1`, … with runs of audio as one.
    said: Vec<String>,
    audio_bytes: usize,
    audio_frames: usize,
}

/// Lets the headset in, noting how it asked.
async fn greet(sock: TcpStream, note: Arc<Mutex<Got>>) -> WebSocketStream<TcpStream> {
    #[allow(clippy::result_large_err)]
    let upgrade = move |req: &Request, mut resp: Response| {
        let mut got = note.lock().unwrap();
        got.path = req.uri().path().to_string();
        let protocol = &req.headers()["Sec-WebSocket-Protocol"];
        got.protocol = protocol.to_str().unwrap().to_string();
        assert!(req.headers().contains_key("Origin"));
        resp.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_static("visionclaw"),
        );
        Ok(resp)
    };
    tokio_tungstenite::accept_hdr_async(sock, upgrade)
        .await
        .unwrap()
}

/// Answers as the server does. `closes_on` ends the connection at that message.
fn server(closes_on: &'static str) -> (String, Arc<Mutex<Got>>) {
    let (url, got, _) = slow_server(closes_on, true);
    (url, got)
}

/// Once it has said that it listens it takes nothing more in until the flag is set.
fn slow_server(closes_on: &'static str, flows: bool) -> (String, Arc<Mutex<Got>>, Arc<AtomicBool>) {
    let flows = Arc::new(AtomicBool::new(flows));
    let line = flows.clone();
    let got = Arc::new(Mutex::new(Got::default()));
    let seen = got.clone();
    let listener = runtime()
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let url = format!("ws://{}/ws/speech", listener.local_addr().unwrap());
    runtime().spawn(async move {
        let (sock, _) = listener.accept().await.unwrap();
        let mut ws = greet(sock, seen.clone()).await;
        while let Some(Ok(message)) = ws.next().await {
            let (note, answer) = match message {
                Message::Binary(b) => {
                    let mut got = seen.lock().unwrap();
                    got.audio_bytes += b.len();
                    got.audio_frames += 1;
                    ("audio".to_string(), None)
                }
                Message::Text(t) => {
                    let v: serde_json::Value = serde_json::from_str(&t).unwrap();
                    let kind = v["type"].as_str().unwrap().trim_start_matches("utterance_");
                    let id = v["id"].clone();
                    let answer = match kind {
                        "status" => r#"{"type":"utterance_status","configured":true}"#.to_string(),
                        "start" => {
                            assert_eq!(v["format"], "pcm_s16le");
                            assert_eq!(v["sampleRate"], 24_000);
                            format!(r#"{{"type":"utterance","id":{id},"state":"listening"}}"#)
                        }
                        "end" => format!(
                            r#"{{"type":"utterance","id":{id},"state":"heard","text":"help"}}"#
                        ),
                        "speak" => {
                            assert_eq!(v["text"], "Going to Violet Gate.");
                            let sound = format!(
                                r#"{{"type":"spoken","id":{id},"state":"audio","audio":"AEA="}}"#
                            );
                            ws.send(Message::Text(sound)).await.unwrap();
                            format!(r#"{{"type":"spoken","id":{id},"state":"end"}}"#)
                        }
                        _ => format!(r#"{{"type":"utterance","id":{id},"state":"cancelled"}}"#),
                    };
                    (format!("{kind} {id}"), Some(answer))
                }
                _ => continue,
            };
            {
                let mut got = seen.lock().unwrap();
                if note != "audio" || got.said.last().map(String::as_str) != Some("audio") {
                    got.said.push(note.clone());
                }
            }
            if note == closes_on {
                return;
            }
            if let Some(answer) = answer {
                ws.send(Message::Text(answer)).await.unwrap();
            }
            while note.starts_with("start") && !line.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    });
    (url, got, flows)
}

fn until(link: &mut Link, want: impl Fn(&LinkEvent) -> bool) -> Vec<LinkEvent> {
    let begun = Instant::now();
    let mut seen = Vec::new();
    while begun.elapsed() < Duration::from_secs(10) {
        for e in link.events() {
            let done = want(&e);
            seen.push(e);
            if done {
                return seen;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("never came; saw {seen:?}");
}

fn is(state: &'static str) -> impl Fn(&LinkEvent) -> bool {
    move |e| matches!(e, LinkEvent::Utterance { state: s, .. } if s == state)
}

fn is_ready(e: &LinkEvent) -> bool {
    matches!(
        e,
        LinkEvent::Ready {
            configured: true,
            ..
        }
    )
}

fn dial(url: &str) -> Link {
    let mut link = Link::open(Dialler::shared().clone(), url.into(), KEY.into());
    until(&mut link, is_ready);
    link
}

#[test]
fn a_sentence_is_asked_for_and_its_sound_comes_back() {
    let (url, _got) = server("");
    let mut link = dial(&url);
    link.speak("Going to Violet Gate.".into());
    let over = |e: &LinkEvent| matches!(e, LinkEvent::Spoken { samples, .. } if samples.is_empty());
    let seen = until(&mut link, over);
    let sound = LinkEvent::Spoken {
        id: 1,
        samples: vec![0.5],
    };
    assert_eq!(seen[0], sound);
    assert_eq!(seen.len(), 2);
}

#[test]
fn an_utterance_goes_out_signed_whole_and_in_order() {
    let (url, got) = server("");
    let mut link = dial(&url);
    // Nothing is open yet, so nothing is sent.
    link.push(&[0.1; 4800]);
    let id = link.start(48_000);
    for _ in 0..10 {
        link.push(&[0.1; 4800]);
    }
    link.finish();
    // Nor after its end.
    link.push(&[0.1; 4800]);
    let seen = until(&mut link, is("heard"));
    assert_eq!(
        seen.last().unwrap(),
        &LinkEvent::Utterance {
            id,
            state: "heard".into(),
            text: "help".into()
        }
    );
    let got = got.lock().unwrap();
    assert_eq!(got.path, "/ws/speech");
    assert!(got.protocol.starts_with("visionclaw, nostr."));
    assert_eq!(got.said, ["status null", "start 1", "audio", "end 1"]);
    // A second at 24 kHz, but for the filter's length.
    assert!(
        got.audio_bytes.abs_diff(48_000) < 200,
        "{}",
        got.audio_bytes
    );
}

/// The server closes a socket that sends it more than 200 frames in ten seconds. The
/// scene hands over what the microphone gave at every physics tick, up to 90 times a second.
#[test]
fn the_longest_hold_stays_well_inside_the_servers_frame_allowance() {
    let (url, got) = server("");
    let mut link = dial(&url);
    link.start(48_000);
    for _ in 0..900 {
        link.push(&[0.1; 533]);
    }
    link.finish();
    until(&mut link, is("heard"));
    let got = got.lock().unwrap();
    assert!(got.audio_frames <= 100, "{} frames", got.audio_frames);
    // None of it is left behind: 479,700 samples at 48 kHz, but for the filter's length.
    assert!(
        got.audio_bytes.abs_diff(479_700) < 200,
        "{}",
        got.audio_bytes
    );
    assert_eq!(got.said, ["status null", "start 1", "audio", "end 1"]);
}

#[test]
fn a_cancelled_utterance_sends_nothing_more() {
    let (url, got) = server("");
    let mut link = dial(&url);
    link.start(48_000);
    link.push(&[0.1; 4800]);
    until(&mut link, is("listening"));
    link.cancel();
    link.push(&[0.1; 4800]);
    link.finish();
    until(&mut link, is("cancelled"));
    std::thread::sleep(Duration::from_millis(100));
    {
        let got = got.lock().unwrap();
        assert_eq!(got.said.last().unwrap(), "cancel 1");
        assert!(got.audio_bytes <= 4800);
        assert!(!got.said.iter().any(|s| s.starts_with("end")));
    }
    // One that is being recognised is given up as well, and the next is another.
    link.start(48_000);
    link.finish();
    link.cancel();
    assert_eq!(link.start(48_000), 3);
}

#[test]
fn a_lost_or_refused_connection_is_said() {
    let (url, _) = server("start 1");
    let mut link = dial(&url);
    link.start(48_000);
    until(&mut link, |e| *e == LinkEvent::Closed);

    let mut link = Link::open(
        Dialler::shared().clone(),
        "ws://127.0.0.1:1/ws/speech".into(),
        KEY.into(),
    );
    until(&mut link, |e| matches!(e, LinkEvent::Failed(_)));
}

/// Seconds of speech at 24 kHz, in the pieces the microphone gives it.
fn say(link: &mut Link, seconds: usize) {
    link.start(24_000);
    until(link, is("listening"));
    for _ in 0..seconds * 10 {
        link.push(&[0.1; 2400]);
    }
}

#[test]
fn on_a_slow_line_speech_counts_as_sending_until_the_server_has_it_all() {
    let (url, got, flows) = slow_server("", false);
    let mut link = dial(&url);
    assert!(!link.sending());
    say(&mut link, 10);
    assert!(!link.sending(), "still held");
    link.finish();
    std::thread::sleep(Duration::from_millis(200));
    link.events();
    assert!(link.sending(), "let go, and the line is stuck");
    flows.store(true, Ordering::SeqCst);
    until(&mut link, is("heard"));
    assert!(!link.sending());
    assert!(got.lock().unwrap().audio_bytes > 470_000);
}

#[test]
fn a_cancel_on_a_slow_line_drops_what_still_waits() {
    // More than the buffers of the two sockets hold.
    const SECONDS: usize = 400;
    let (url, got, flows) = slow_server("", false);
    let mut link = dial(&url);
    say(&mut link, SECONDS);
    link.finish();
    link.cancel();
    assert!(link.sending(), "what the socket already has is on its way");
    flows.store(true, Ordering::SeqCst);
    until(&mut link, is("cancelled"));
    assert!(!link.sending());
    let got = got.lock().unwrap();
    assert!(
        got.audio_bytes < SECONDS * 48_000 * 3 / 4,
        "{}",
        got.audio_bytes
    );
    assert!(!got.said.iter().any(|s| s.starts_with("end")));
}

/// The client then closes the connection (`voice_control.gd` CANCEL_MAX_SEC). Until it does,
/// what the socket holds may still be going out.
#[test]
fn a_cancel_that_is_never_answered_counts_as_sending_until_the_connection_closes() {
    let (url, _, _flows) = slow_server("", false);
    let mut link = dial(&url);
    say(&mut link, 1);
    link.finish();
    link.cancel();
    std::thread::sleep(Duration::from_millis(300));
    link.events();
    assert!(link.sending());
    let next = Link::open(Dialler::shared().clone(), url, KEY.into());
    drop(std::mem::replace(&mut link, next));
    assert!(!link.sending());
}

/// The server is there, pings, and says so again and again, but not what became of the words.
#[test]
fn pings_and_status_are_no_answer_to_what_was_said() {
    let listener = runtime()
        .block_on(TcpListener::bind("127.0.0.1:0"))
        .unwrap();
    let url = format!("ws://{}/ws/speech", listener.local_addr().unwrap());
    let server = runtime().spawn(async move {
        let (sock, _) = listener.accept().await.unwrap();
        let mut ws = greet(sock, Arc::default()).await;
        let mut said = Vec::new();
        let mut beat = tokio::time::interval(Duration::from_millis(5));
        loop {
            tokio::select! {
                _ = beat.tick() => {
                    let status = r#"{"type":"utterance_status","configured":true}"#;
                    let sent = ws.send(Message::Ping(Vec::new())).await.is_ok()
                        && ws.send(Message::Text(status.into())).await.is_ok();
                    if !sent {
                        return said;
                    }
                }
                message = ws.next() => match message {
                    Some(Ok(Message::Text(t))) => {
                        let v: serde_json::Value = serde_json::from_str(&t).unwrap();
                        said.push(v["type"].as_str().unwrap().to_string());
                    }
                    Some(Ok(_)) => {}
                    _ => return said,
                },
            }
        }
    });
    let mut link = dial(&url);
    link.start(24_000);
    link.push(&[0.1; 24_000]);
    let hears_status = |link: &mut Link| {
        for _ in 0..50 {
            let seen = until(link, is_ready);
            assert!(!seen.contains(&LinkEvent::Closed));
            assert!(link.sending());
        }
    };
    link.finish();
    hears_status(&mut link);
    link.cancel();
    hears_status(&mut link);
    // What voice_control.gd does when its patience is at an end. The server sees it go.
    drop(link);
    let said = runtime().block_on(server).unwrap();
    assert_eq!(
        said,
        [
            "utterance_status",
            "utterance_start",
            "utterance_end",
            "utterance_cancel"
        ]
    );
}

#[test]
fn a_lost_connection_is_not_sending() {
    let (url, _) = server("end 1");
    let mut link = dial(&url);
    say(&mut link, 1);
    link.finish();
    until(&mut link, |e| *e == LinkEvent::Closed);
    std::thread::sleep(Duration::from_millis(50));
    assert!(!link.sending());
}
