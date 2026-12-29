//! VisionClaw Quest 3 native APK — gdext hot-path crate (PRD-008).
//!
//! Owns:
//! - 0x03 V3 graph position frame decode (`binary_protocol`)
//! - 0x43 avatar pose presence client (`presence`) — wire format from
//!   `visionclaw_xr_presence::wire`
//! - 0x44 agent co-presence {state, gaze, attention} — codec in
//!   `visionclaw_xr_presence::agent_presence`, driven by `avatar_state`
//! - BIP-340 Schnorr challenge signing (`signer`)
//! - tokio-tungstenite sockets + main-thread inbox pumps (`transport`, `runtime`)
//!   and the graph socket's client ping and read deadline (`liveness`)
//! - hand-tracking ray cast + pinch detection (`interaction`)
//! - unified head/eye gaze ray with one-euro smoothing (`gaze`)
//! - three-resolver selection arbiter (`selection`)
//! - Hall's-zones proxemics arc solver (`proxemics`)
//! - per-agent activity + gaze-attention model (`avatar_state`)
//! - distance-bucket LOD policy (`lod`)
//! - desktop semantic encoding, attention heat and beat clock ports
//!   (`semantic`, `attention`, `beat`) and their Godot glue (`pulse`)
//! - co-analysis questions (ADR-2282): requests, state, words and the mark (`candidates`)
//! - which nodes carry a title, and where it stands (`title_pick`)
//! - spatial voice routing surface (`webrtc_audio`)
//! - hold to talk (ADR-2262): what may be said and which node a spoken name means
//!   (`voice_command`), and the socket that carries held speech (`voice_link`)
//! - Gaussian splat scenes (ADR-2170): the tier governor (`splat_governor`), the
//!   verified loader and data-texture packer (`splat_loader`) and the CPU depth
//!   sort (`splat_sort`); the splat account itself lives in `frame_budget`
//!
//! GDScript drives scene composition only; this crate owns every byte that
//! crosses the wire and every threshold that gates a pose / hit / level.

// `chunks_exact(N)` with a constant N is kept over `as_chunks::<N>()`: the HP
// builds with whatever toolchain it has, and `as_chunks` needs Rust 1.88.
// `unknown_lints` keeps an older clippy from failing on the newer lint name.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

pub mod attention;
pub mod avatar_state;
pub mod beat;
pub mod binary_protocol;
pub mod candidates;
pub mod cloud_frame;
pub mod domain_palette;
pub mod frame_budget;
pub mod gaze;
pub mod hand_gesture;
pub mod highlight;
pub mod hulls;
pub mod interaction;
pub mod link_index;
pub mod link_packer;
pub mod liveness;
pub mod lod;
pub mod memory_cloud;
pub mod memory_query;
pub mod memory_route;
pub mod perf_fixture;
pub mod ports;
pub mod pose_pacer;
pub mod presence;
pub mod proxemics;
#[cfg(not(test))]
pub mod pulse;
pub mod render_store;
pub mod runtime;
pub mod secure;
pub mod selection;
pub mod semantic;
pub mod settings_sync;
pub mod signer;
pub mod splat_governor;
pub mod splat_loader;
pub mod splat_sort;
pub mod thread_cpu;
pub mod title_pick;
pub mod transport;
pub mod voice_command;
pub mod voice_link;
pub mod webrtc_audio;

#[cfg(not(test))]
use godot::prelude::*;

#[cfg(not(test))]
struct VisionclawXrExtension;

#[cfg(not(test))]
#[gdextension]
unsafe impl ExtensionLibrary for VisionclawXrExtension {
    fn on_level_init(level: InitLevel) {
        if level == InitLevel::Scene {
            init_tracing();
        }
    }
}

/// Install a `tracing` subscriber once the Scene level is up. Without this every
/// `tracing::{error,warn,info}` in the transport/presence path emits to no
/// subscriber and is silently dropped. Quest builds route to logcat via
/// `tracing-android`; the desktop sidecar prints to stdout so connection
/// attempts and decode errors surface in `docker logs`.
#[cfg(not(test))]
fn init_tracing() {
    use std::sync::Once;
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        #[cfg(target_os = "android")]
        {
            use tracing_subscriber::layer::SubscriberExt;
            use tracing_subscriber::util::SubscriberInitExt;
            if let Ok(layer) = tracing_android::layer("visionclaw-xr") {
                let _ = tracing_subscriber::registry().with(layer).try_init();
            }
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = tracing_subscriber::fmt()
                .with_max_level(tracing::Level::INFO)
                .with_target(true)
                .try_init();
        }
    });
}
