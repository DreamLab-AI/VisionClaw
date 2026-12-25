//! Enter a presence room as the headset does, and say what the server answered.
//!
//! It runs the headset's own code ([`spawn_presence`]) with a key made for this one run, which is
//! never printed. `tests/presence_relay.rs` of the server uses it as the headset, and gives it a
//! key of its own making in `HANDSHAKE_TEST_SECRET` (hex), to see that it enters as that key. The
//! headset's stored key is never read.
//!
//!   XR_BACKEND_WS=ws://127.0.0.1:4000 cargo run --example live_handshake
//!
//! `ROOM_URN` names another room. Exit code: 0 let in, 2 refused, 1 not reached.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::watch;
use visionclaw_xr_gdext::presence::PresenceInbound;
use visionclaw_xr_gdext::transport::spawn_presence;
use visionclaw_xr_presence::ParticipantState;

const WAIT: Duration = Duration::from_secs(30);

fn main() {
    let base = std::env::var("XR_BACKEND_WS").unwrap_or_else(|_| "ws://localhost:4000".to_string());
    let room = std::env::var("ROOM_URN")
        .unwrap_or_else(|_| "urn:visionclaw:room:sha256-12-deadbeefcafe".to_string());
    let url = format!("{}/ws/presence", base.trim_end_matches('/'));
    println!("dialling {url}");

    let inbox = Arc::new(Mutex::new(VecDeque::new()));
    let state = watch::Sender::new(ParticipantState::default());
    let _session = spawn_presence(
        url,
        room,
        "live-handshake-probe".to_string(),
        std::env::var("HANDSHAKE_TEST_SECRET").unwrap_or_default(), // empty: one is made
        inbox.clone(),
        state.subscribe(),
    );
    let started = Instant::now();
    let mut code = 1;
    while started.elapsed() < WAIT {
        let next = inbox.lock().expect("inbox").pop_front();
        match next {
            Some(PresenceInbound::Joined { avatar_id, members }) => {
                println!("joined as {avatar_id}; {} in the room", members.len());
                std::process::exit(0);
            }
            Some(PresenceInbound::Kicked(reason)) => {
                println!("refused: {} {}", reason.code, reason.text);
                code = 2;
            }
            Some(PresenceInbound::Failed(problem)) => {
                println!("failed: {problem}");
                code = 2;
            }
            Some(PresenceInbound::Disconnected) => std::process::exit(code),
            Some(_) => {}
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    println!("no answer in {WAIT:?}");
    std::process::exit(1);
}
