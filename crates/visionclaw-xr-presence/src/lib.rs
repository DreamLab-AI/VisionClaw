//! Transport-agnostic XR presence library for VisionClaw.
//!
//! This crate is the single source of truth for both avatar pose layouts
//! (opcode 0x43: [`wire`] from a headset, [`room_frame`] to one), the `PresenceRoom` aggregate invariants, and pose validators.
//! It is consumed by both the Rust server (`src/handlers/presence_handler.rs`,
//! `src/actors/presence_actor.rs`) and the Godot client gdext crate
//! (`xr-client/rust/`).
//!
//! No transport (Actix, tokio-tungstenite, godot signal) is assumed — see
//! [`ports`] for the trait abstractions injected by each consumer.

pub mod agent_presence;
pub mod delta;
pub mod error;
pub mod participants;
pub mod ports;
pub mod room;
pub mod room_frame;
pub mod types;
pub mod validate;
pub mod wire;

pub use agent_presence::{
    decode_agent_presence, dequantise_dir, encode_agent_presence, quantise_dir, AgentActivity,
    AgentPresence, AgentPresenceBatch, AgentPresenceDelta, AttentionTarget, PresenceChannel,
    OPCODE_AGENT_PRESENCE,
};
pub use delta::{PoseDelta, TransformMask};
pub use error::{RoomError, SignInError, ValidationError, WireError};
pub use participants::{
    clean_name, is_question_id, HeadPosition, HeadsetSays, Participant, ParticipantState,
    RoomParticipants, Surface,
};
pub use ports::{Broadcaster, IdentityVerifier, RoomAdmission, RoomSignIn};
pub use room::{AvatarState, PresenceRoom};
pub use room_frame::{decode_room_frame, encode_room_frame, RoomFrame, RoomPose};
pub use types::{Aabb, AvatarId, AvatarMetadata, Did, HandPose, PoseFrame, RoomId, Transform};
pub use validate::{
    hand_reach, joint_anatomy, monotonic_timestamp, velocity_gate, world_bounds,
    DEFAULT_HAND_REACH_M,
};
pub use wire::{decode, encode, OPCODE_AVATAR_POSE};
