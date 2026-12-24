//! Presence WebSocket client for `/ws/presence`.
//!
//! Protocol (server-initiated, authoritative source `src/handlers/presence_handler.rs`):
//! ```text
//! 1. server -> client  {"type":"challenge","nonce":<64hex>,"ts":<u64>,"sign_in":"nip98"}
//! 2. client -> server  {"type":"auth","event":<base64 NIP-98 event>,"room_id":<urn>,
//!                       "metadata":{"display_name":<str>,"model_uri":<null|str>}}
//! 3. server -> client  {"type":"joined","room_id":<urn>,"avatar_id":<urn>,
//!                       "members":[{did,display_name,model_uri,local_id}]}
//! ```
//! Then bidirectional binary 0x43 pose traffic plus text room events
//! (`avatar_joined` / `avatar_left`). A server that also seats people at desks sends `participants`
//! (ADR-2260), and only to such a server does this client say what its user has selected and holds.
//! The event names the address this headset dialled, the room it asked for and the challenge, so it
//! is good for one server and one room (ADR-2264). A server whose challenge lacks `sign_in` wants a
//! signature that names none of them. It gets nothing at all.
//!
//! Inbound multi-avatar broadcast ("sibling") frames differ from the single
//! `wire::encode` layout — see [`decode_sibling_frame`].

// gdext's #[godot_api] expands to closures returning its own CallError
// (176 bytes); that generated code is outside this crate's control.
#![allow(clippy::result_large_err)]

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::info;
#[cfg(not(test))]
use tracing::warn;

use visionclaw_xr_presence::ports::SIGN_IN_NIP98;
use visionclaw_xr_presence::wire::{encode, OPCODE_AVATAR_POSE};
use visionclaw_xr_presence::{
    AvatarId, AvatarMetadata, Did, HeadsetSays, Participant, ParticipantState, PoseFrame, RoomId,
    Transform, WireError,
};

use crate::ports::{CloseReason, Signer, SignerError, TransportError, WsMessage, WsTransport};

#[cfg(not(test))]
use godot::prelude::*;

#[derive(Debug, Clone, Error)]
pub enum PresenceError {
    #[error("transport: {0}")]
    Transport(#[from] TransportError),
    #[error("signer: {0}")]
    Signer(#[from] SignerError),
    #[error("wire: {0}")]
    Wire(#[from] WireError),
    #[error("protocol failure: {0}")]
    Protocol(String),
    /// It asks for a signature that would be good for any server, which is given to none.
    #[error("the server is too old for this headset")]
    OldServer,
    #[error("server rejected handshake: {0}")]
    Rejected(String),
    #[error("server closed the connection: {} ({})", .0.text, .0.code)]
    Closed(CloseReason),
}

// --- wire message types (match server serde tags exactly) --------------------

/// One peer in the `joined` roster / `avatar_joined` event.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MemberDescriptor {
    pub did: String,
    pub display_name: String,
    #[serde(default)]
    pub model_uri: Option<String>,
    /// Server-assigned stable id echoed in every sibling pose frame. `None`
    /// until the server announces it (see task: local_id↔avatar mapping).
    #[serde(default)]
    pub local_id: Option<u32>,
}

/// Every text frame the server can send on `/ws/presence`. `challenge` and
/// `joined` are the handshake; `avatar_joined` / `avatar_left` are live room
/// events delivered after join.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Challenge {
        nonce: String,
        /// How the server wants it answered; a server from before ADR-2264 does not say.
        #[serde(default)]
        sign_in: Option<String>,
    },
    Joined {
        room_id: String,
        avatar_id: String,
        members: Vec<MemberDescriptor>,
    },
    AvatarJoined {
        avatar_id: String,
        did: String,
        display_name: String,
        #[serde(default)]
        local_id: Option<u32>,
    },
    AvatarLeft {
        avatar_id: String,
        #[serde(default)]
        did: Option<String>,
    },
    /// Everybody else in the room, at desks too; it replaces the last list.
    Participants { participants: Vec<Participant> },
}

/// The single `auth` reply the client sends after a `challenge`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientMessage {
    Auth {
        event: String,
        room_id: String,
        metadata: ClientMetadata,
    },
}

#[derive(Debug, Clone, Serialize)]
struct ClientMetadata {
    display_name: String,
    model_uri: Option<String>,
}

/// Result of a successful handshake.
#[derive(Debug, Clone, PartialEq)]
pub struct JoinedState {
    pub avatar_id: String,
    pub members: Vec<MemberDescriptor>,
}

// --- sibling (multi-avatar broadcast) frame ---------------------------------

/// One peer pose inside a sibling broadcast frame, keyed by the server's
/// `local_id` (the URN is delivered separately via room events).
#[derive(Debug, Clone, PartialEq)]
pub struct SiblingPose {
    pub local_id: u32,
    pub frame: PoseFrame,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SiblingBatch {
    pub broadcast_seq: u64,
    pub room_id_u32: u32,
    pub poses: Vec<SiblingPose>,
}

const SLOT_HEAD: u8 = 0b001;
const SLOT_LEFT: u8 = 0b010;
const SLOT_RIGHT: u8 = 0b100;
const SIBLING_HEADER: usize = 1 + 8 + 4 + 2; // opcode + seq + room_u32 + count

/// Decode the server's multi-avatar broadcast frame.
///
/// Layout (little-endian, `src/actors/presence_actor.rs::build_broadcast_frame`):
/// ```text
/// [u8 opcode=0x43][u64 broadcast_seq][u32 room_id][u16 user_count]
/// per user: [u32 local_id][u64 timestamp_us][u8 mask][{28}*popcount(mask) transforms]
/// ```
/// `mask` bit0=head bit1=left_hand bit2=right_hand; head is always present.
pub fn decode_sibling_frame(bytes: &[u8]) -> Result<SiblingBatch, PresenceError> {
    if bytes.len() < SIBLING_HEADER {
        return Err(PresenceError::Protocol(format!(
            "sibling frame too short: {} < {}",
            bytes.len(),
            SIBLING_HEADER
        )));
    }
    if bytes[0] != OPCODE_AVATAR_POSE {
        return Err(PresenceError::Protocol(format!(
            "sibling opcode 0x{:02x}, expected 0x{:02x}",
            bytes[0], OPCODE_AVATAR_POSE
        )));
    }
    let broadcast_seq = u64::from_le_bytes(bytes[1..9].try_into().unwrap());
    let room_id_u32 = u32::from_le_bytes(bytes[9..13].try_into().unwrap());
    let user_count = u16::from_le_bytes(bytes[13..15].try_into().unwrap()) as usize;

    let mut cursor = SIBLING_HEADER;
    let mut poses = Vec::with_capacity(user_count);
    for _ in 0..user_count {
        if cursor + 4 + 8 + 1 > bytes.len() {
            return Err(PresenceError::Protocol(
                "sibling user header truncated".into(),
            ));
        }
        let local_id = u32::from_le_bytes(bytes[cursor..cursor + 4].try_into().unwrap());
        cursor += 4;
        let timestamp_us = u64::from_le_bytes(bytes[cursor..cursor + 8].try_into().unwrap());
        cursor += 8;
        let mask = bytes[cursor];
        cursor += 1;
        if mask & SLOT_HEAD == 0 || mask & !(SLOT_HEAD | SLOT_LEFT | SLOT_RIGHT) != 0 {
            return Err(PresenceError::Protocol(format!(
                "bad sibling mask 0x{mask:02x}"
            )));
        }
        let count = (mask & SLOT_HEAD != 0) as usize
            + (mask & SLOT_LEFT != 0) as usize
            + (mask & SLOT_RIGHT != 0) as usize;
        let need = count * Transform::WIRE_SIZE;
        if cursor + need > bytes.len() {
            return Err(PresenceError::Protocol(
                "sibling transforms truncated".into(),
            ));
        }
        let head_raw = read_transform(&bytes[cursor..cursor + Transform::WIRE_SIZE]);
        cursor += Transform::WIRE_SIZE;
        let left_hand = if mask & SLOT_LEFT != 0 {
            let t = read_transform(&bytes[cursor..cursor + Transform::WIRE_SIZE]);
            cursor += Transform::WIRE_SIZE;
            sanitize_transform(t)
        } else {
            None
        };
        let right_hand = if mask & SLOT_RIGHT != 0 {
            let t = read_transform(&bytes[cursor..cursor + Transform::WIRE_SIZE]);
            cursor += Transform::WIRE_SIZE;
            sanitize_transform(t)
        } else {
            None
        };
        // Head drives the whole avatar transform; a poisoned head is unusable, so
        // drop the entire pose rather than render an avatar at NaN/off-world.
        let head = match sanitize_transform(head_raw) {
            Some(h) => h,
            None => continue,
        };
        poses.push(SiblingPose {
            local_id,
            frame: PoseFrame {
                timestamp_us,
                head,
                left_hand,
                right_hand,
            },
        });
    }
    Ok(SiblingBatch {
        broadcast_seq,
        room_id_u32,
        poses,
    })
}

/// Hard-reject bound (metres) for a pose position component.
const POSE_LIMIT_M: f32 = 10_000.0;
/// Sane world half-extent (metres); finite positions are clamped here.
const POSE_CLAMP_M: f32 = 400.0;
/// A quaternion within this tolerance of unit length is accepted as-is;
/// otherwise it is renormalised (or rejected if degenerate).
const QUAT_UNIT_TOL: f32 = 1e-2;
/// Minimum quaternion norm treated as non-degenerate.
const QUAT_MIN_NORM: f32 = 1e-3;

/// Validate/repair an inbound transform. Returns `None` when a position
/// component is non-finite or beyond [`POSE_LIMIT_M`], or the quaternion is
/// non-finite/degenerate. Finite positions are clamped to [`POSE_CLAMP_M`] and a
/// non-unit (but healthy) quaternion is renormalised so avatar bases stay valid.
fn sanitize_transform(mut t: Transform) -> Option<Transform> {
    for c in t.position.iter() {
        if !c.is_finite() || c.abs() > POSE_LIMIT_M {
            return None;
        }
    }
    for c in t.position.iter_mut() {
        *c = c.clamp(-POSE_CLAMP_M, POSE_CLAMP_M);
    }
    let q = t.rotation;
    let norm_sq = q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3];
    if !norm_sq.is_finite() || norm_sq < QUAT_MIN_NORM * QUAT_MIN_NORM {
        return None;
    }
    let norm = norm_sq.sqrt();
    if (norm - 1.0).abs() > QUAT_UNIT_TOL {
        for c in t.rotation.iter_mut() {
            *c /= norm;
        }
    }
    Some(t)
}

fn read_transform(slice: &[u8]) -> Transform {
    let mut position = [0f32; 3];
    let mut rotation = [0f32; 4];
    for (i, chunk) in slice[..12].as_chunks::<4>().0.iter().enumerate() {
        position[i] = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    for (i, chunk) in slice[12..28].as_chunks::<4>().0.iter().enumerate() {
        rotation[i] = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
    }
    Transform { position, rotation }
}

// --- handshake client --------------------------------------------------------

pub struct PresenceClient<T: WsTransport, S: Signer> {
    transport: Arc<T>,
    signer: Arc<S>,
    room: RoomId,
    address: String,
    avatar: Option<AvatarId>,
}

impl<T: WsTransport, S: Signer> PresenceClient<T, S> {
    /// `address` is the `http(s)` URL of the socket as it was dialled. Whoever signs in names it,
    /// so it must not come from anything the server said.
    pub fn new(transport: Arc<T>, signer: Arc<S>, room: RoomId, address: String) -> Self {
        Self {
            transport,
            signer,
            room,
            address,
            avatar: None,
        }
    }

    /// Run the server-initiated challenge -> auth -> joined handshake.
    pub async fn handshake(
        &mut self,
        display_name: String,
        model_uri: Option<String>,
    ) -> Result<JoinedState, PresenceError> {
        // 1. challenge
        let (nonce, sign_in) = match self.recv_server_message().await? {
            ServerMessage::Challenge { nonce, sign_in } => (nonce, sign_in),
            other => {
                return Err(PresenceError::Protocol(format!(
                    "expected challenge, got {other:?}"
                )))
            }
        };
        match sign_in.as_deref() {
            Some(SIGN_IN_NIP98) => {}
            None => return Err(PresenceError::OldServer),
            Some(other) => {
                return Err(PresenceError::Protocol(format!(
                    "a sign-in this headset does not know: {other:?}"
                )))
            }
        }
        let challenge = decode_nonce(&nonce)?;

        // 2. auth
        let event = self
            .signer
            .sign_room_entry(&self.address, &self.room, &challenge)?;
        let auth = ClientMessage::Auth {
            event,
            room_id: self.room.as_str().to_owned(),
            metadata: ClientMetadata {
                display_name,
                model_uri,
            },
        };
        let auth_json = serde_json::to_string(&auth)
            .map_err(|e| PresenceError::Protocol(format!("encode auth: {e}")))?;
        self.transport.send_text(auth_json).await?;

        // 3. joined
        match self.recv_server_message().await? {
            ServerMessage::Joined {
                avatar_id, members, ..
            } => {
                self.avatar = Some(
                    AvatarId::parse(avatar_id.clone())
                        .map_err(|e| PresenceError::Protocol(format!("joined avatar_id: {e}")))?,
                );
                info!(room = %self.room, members = members.len(), "presence joined");
                Ok(JoinedState { avatar_id, members })
            }
            other => Err(PresenceError::Rejected(format!(
                "expected joined, got {other:?}"
            ))),
        }
    }

    async fn recv_server_message(&self) -> Result<ServerMessage, PresenceError> {
        match self.transport.recv().await? {
            WsMessage::Text(t) => serde_json::from_str(&t)
                .map_err(|e| PresenceError::Protocol(format!("decode server msg: {e}"))),
            WsMessage::Binary(_) => Err(PresenceError::Protocol(
                "expected text handshake frame, got binary".into(),
            )),
            WsMessage::Close(Some(reason)) => Err(PresenceError::Closed(reason)),
            WsMessage::Close(None) => Err(PresenceError::Rejected(
                "server closed during handshake".into(),
            )),
        }
    }

    pub async fn send_pose(&self, frame: &PoseFrame) -> Result<(), PresenceError> {
        let avatar = self.avatar.as_ref().ok_or_else(|| {
            PresenceError::Protocol("send_pose before successful handshake".into())
        })?;
        let bytes = encode(frame, &self.room, avatar)?;
        self.transport.send_binary(bytes).await?;
        Ok(())
    }

    /// Say what this user has selected and holds, and where their head is in the graph. Only for a
    /// room that has sent `participants`: an older server ends the session on any text.
    pub async fn send_state(&self, state: &ParticipantState) -> Result<(), PresenceError> {
        let text = serde_json::to_string(&HeadsetSays::ParticipantState(state.clone()))
            .map_err(|e| PresenceError::Protocol(format!("participant state: {e}")))?;
        self.transport.send_text(text).await?;
        Ok(())
    }

    pub fn avatar_id(&self) -> Option<&AvatarId> {
        self.avatar.as_ref()
    }
}

fn decode_nonce(hex_str: &str) -> Result<[u8; 32], PresenceError> {
    let raw = hex::decode(hex_str.trim())
        .map_err(|e| PresenceError::Protocol(format!("nonce hex: {e}")))?;
    let arr: [u8; 32] = raw
        .as_slice()
        .try_into()
        .map_err(|_| PresenceError::Protocol(format!("nonce len {} != 32", raw.len())))?;
    Ok(arr)
}

pub fn current_micros() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0)
}

pub fn into_avatar_metadata(member: &MemberDescriptor) -> Result<AvatarMetadata, PresenceError> {
    let did = Did::parse(member.did.clone())
        .map_err(|e| PresenceError::Protocol(format!("bad DID in member: {e}")))?;
    Ok(AvatarMetadata {
        did,
        display_name: member.display_name.clone(),
        model_uri: member.model_uri.clone(),
    })
}

// --- Godot node: inbox + poll + outbound pose channel ------------------------

/// Network -> main-thread events for `/ws/presence`. The async pump can never
/// touch Godot objects (not `Send`); it pushes these, and `poll()` drains them
/// on the scene-tree thread to emit signals. Plain transport data type (no Godot
/// deps) so the transport module can use it under `cfg(test)`.
pub enum PresenceInbound {
    Connected,
    /// The connection could not be made, and why. `Disconnected` follows.
    Failed(crate::secure::Problem),
    Disconnected,
    Joined {
        avatar_id: String,
        members: Vec<MemberDescriptor>,
    },
    AvatarJoined {
        local_id: Option<u32>,
        avatar_id: String,
        did: String,
        display_name: String,
    },
    AvatarLeft {
        avatar_id: String,
    },
    Pose(SiblingBatch),
    Participants(Vec<Participant>),
    /// The server ended the session, or refused to begin it, and said why. `Disconnected` follows.
    Kicked(CloseReason),
}

/// Someone else in the room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub avatar_id: String,
    pub did: String,
    pub display_name: String,
}

/// Which avatar each `local_id` in a pose frame stands for, in the present session.
#[derive(Debug, Default)]
pub struct Roster {
    avatars: HashMap<u32, String>,
}

impl Roster {
    /// Forget everyone: the session is over, or another begins.
    pub fn clear(&mut self) {
        self.avatars.clear();
    }

    /// Start again from the room as `joined` describes it, and return everyone else in it. The
    /// server lists the joiner too, as `own_avatar_id`. A member whose key is malformed has no
    /// avatar and is left out.
    pub fn start(&mut self, own_avatar_id: &str, members: &[MemberDescriptor]) -> Vec<Peer> {
        self.clear();
        let mut peers = Vec::with_capacity(members.len());
        for member in members {
            let Ok(did) = Did::parse(member.did.clone()) else {
                continue;
            };
            let avatar_id = AvatarId::from_did(&did).as_str().to_owned();
            if avatar_id == own_avatar_id {
                continue;
            }
            self.joined(member.local_id, &avatar_id);
            peers.push(Peer {
                avatar_id,
                did: member.did.clone(),
                display_name: member.display_name.clone(),
            });
        }
        peers
    }

    /// `avatar_id` has come in, and its poses carry `local_id`.
    pub fn joined(&mut self, local_id: Option<u32>, avatar_id: &str) {
        if let Some(id) = local_id {
            self.avatars.insert(id, avatar_id.to_owned());
        }
    }

    /// `avatar_id` has gone.
    pub fn left(&mut self, avatar_id: &str) {
        self.avatars.retain(|_, avatar| avatar != avatar_id);
    }

    /// Whose pose `local_id` is.
    pub fn avatar(&self, local_id: u32) -> Option<&str> {
        self.avatars.get(&local_id).map(String::as_str)
    }
}

#[cfg(not(test))]
use crate::pose_pacer::{PoseClock, PosePacer};
#[cfg(not(test))]
use std::collections::VecDeque;
#[cfg(not(test))]
use std::sync::Mutex;
#[cfg(not(test))]
use tokio::sync::watch;

#[cfg(not(test))]
#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct PresenceClientNode {
    inbox: Arc<Mutex<VecDeque<PresenceInbound>>>,
    outbound: Option<tokio::sync::mpsc::UnboundedSender<PoseFrame>>,
    /// What this user points at now. A session sends the newest, and only if its room asks.
    state: watch::Sender<ParticipantState>,
    handle: Option<crate::transport::ConnHandle>,
    roster: Roster,
    /// Whether the server has let us in. Poses before that have nowhere to go.
    joined: bool,
    pacer: PosePacer,
    clock: PoseClock,
    base: Base<RefCounted>,
}

#[cfg(not(test))]
#[godot_api]
impl PresenceClientNode {
    /// A session has begun: whoever was shown before may be gone. `avatar_joined` follows for each
    /// person already in the room.
    #[signal]
    fn roster_reset();

    /// `avatar_joined` has now been emitted for each person who was in the room before this one.
    /// Whoever follows came later.
    #[signal]
    fn roster_complete();

    #[signal]
    fn avatar_joined(did: GString, display_name: GString, avatar_id: GString);

    #[signal]
    fn avatar_left(avatar_id: GString);

    #[signal]
    fn avatar_pose_updated(
        avatar_id: GString,
        head_pos: Vector3,
        head_rot: Quaternion,
        has_left: bool,
        has_right: bool,
        left_pos: Vector3,
        left_rot: Quaternion,
        right_pos: Vector3,
        right_rot: Quaternion,
    );

    /// The server ended the session or refused it. `code` is the websocket close code
    /// (`docs/reference/websocket-protocol.md`). `connection_changed(false)` follows.
    #[signal]
    fn presence_kicked(code: i64, reason: GString);

    /// Everybody else in the room, at desks and in headsets, and what each points at: a JSON list of
    /// `{did, name, surface, selected?, held?}`. It replaces the last one. A server that does not
    /// seat people at desks never sends one.
    #[signal]
    fn participants_changed(participants: GString);

    #[signal]
    fn connection_changed(connected: bool);

    /// The connection could not be made: a [`crate::secure::Problem`] as JSON.
    /// `connection_changed(false)` follows.
    #[signal]
    fn connection_failed(problem: GString);

    #[func]
    fn create() -> Gd<Self> {
        Gd::from_init_fn(|base| Self {
            inbox: Arc::new(Mutex::new(VecDeque::new())),
            outbound: None,
            state: watch::Sender::new(ParticipantState::default()),
            handle: None,
            roster: Roster::default(),
            joined: false,
            pacer: PosePacer::default(),
            clock: PoseClock::new(current_micros()),
            base,
        })
    }

    /// Connect to `/ws/presence`, run the challenge/auth/joined handshake with a
    /// freshly generated (or provided) Nostr identity, and start pumping pose
    /// traffic. `secret_hex` empty => ephemeral identity. Non-blocking.
    #[func]
    fn join(
        &mut self,
        url: GString,
        room_urn: GString,
        display_name: GString,
        secret_hex: GString,
    ) {
        // An inbox of its own: what an earlier session still has to say is not about this one.
        self.close();
        let (handle, tx) = crate::transport::spawn_presence(
            url.to_string(),
            room_urn.to_string(),
            display_name.to_string(),
            secret_hex.to_string(),
            self.inbox.clone(),
            self.state.subscribe(),
        );
        self.handle = Some(handle);
        self.outbound = Some(tx);
    }

    #[func]
    fn close(&mut self) {
        if let Some(h) = self.handle.take() {
            h.abort();
        }
        self.outbound = None;
        self.inbox = Arc::new(Mutex::new(VecDeque::new()));
        self.roster.clear();
        self.joined = false;
    }

    /// What this user has selected (`-1` for nothing) and holds, as ids of the knowledge graph, and
    /// where their head is in that graph's coordinates. Call it whenever that may have changed; the
    /// newest is sent, and only to a room that has said it can use it.
    #[func]
    fn set_participant_state(
        &mut self,
        selected: i64,
        held: PackedInt32Array,
        head: Vector3,
        has_head: bool,
    ) {
        let next = ParticipantState {
            selected: u32::try_from(selected).ok(),
            held: held
                .as_slice()
                .iter()
                .filter_map(|id| u32::try_from(*id).ok())
                .collect(),
            head: has_head.then_some([head.x, head.y, head.z]),
        }
        .checked();
        self.state.send_if_modified(|now| {
            let changed = *now != next;
            *now = next;
            changed
        });
    }

    /// Offer the present pose of head and hands, in the room frame (`docs/XR-client.md`). Call it
    /// on every tick: [`PosePacer`] decides which are sent, as 0x43 frames, and at what rate.
    /// Returns whether this one was. Nothing is sent outside a session.
    /// The flat Vector3/Quaternion arg list mirrors the XR tracker outputs the
    /// GDScript caller already holds, avoiding a per-frame Dictionary allocation.
    #[allow(clippy::too_many_arguments)]
    #[func]
    fn send_pose(
        &mut self,
        head_pos: Vector3,
        head_rot: Quaternion,
        left_pos: Vector3,
        left_rot: Quaternion,
        right_pos: Vector3,
        right_rot: Quaternion,
        has_left: bool,
        has_right: bool,
    ) -> bool {
        let (true, Some(tx)) = (self.joined, self.outbound.as_ref()) else {
            return false;
        };
        let frame = self.pacer.next(
            self.clock.now_us(),
            transform_of(head_pos, head_rot),
            has_left.then(|| transform_of(left_pos, left_rot)),
            has_right.then(|| transform_of(right_pos, right_rot)),
        );
        frame.is_some_and(|frame| tx.send(frame).is_ok())
    }

    /// Drain queued network events on the scene-tree thread and emit signals.
    /// Call once per frame.
    #[func]
    fn poll(&mut self) {
        let drained: Vec<PresenceInbound> = {
            let Ok(mut q) = self.inbox.lock() else {
                return;
            };
            q.drain(..).collect()
        };
        for ev in drained {
            self.dispatch(ev);
        }
    }

    /// Decode an explicit sibling frame (e.g. captured fixture) and emit poses.
    #[func]
    fn ingest_pose_bytes(&mut self, bytes: PackedByteArray) {
        match decode_sibling_frame(bytes.as_slice()) {
            Ok(batch) => self.emit_batch(&batch),
            Err(e) => warn!(err = %e, "presence sibling decode failed"),
        }
    }
}

#[cfg(not(test))]
impl PresenceClientNode {
    fn dispatch(&mut self, ev: PresenceInbound) {
        match ev {
            PresenceInbound::Connected => {
                self.base_mut()
                    .emit_signal("connection_changed", &[Variant::from(true)]);
            }
            PresenceInbound::Failed(problem) => {
                let json = GString::from(problem.to_json());
                self.base_mut()
                    .emit_signal("connection_failed", &[Variant::from(json)]);
            }
            PresenceInbound::Disconnected => {
                self.roster.clear();
                self.joined = false;
                self.base_mut()
                    .emit_signal("connection_changed", &[Variant::from(false)]);
            }
            PresenceInbound::Joined { avatar_id, members } => {
                let peers = self.roster.start(&avatar_id, &members);
                self.pacer.reset();
                self.joined = true;
                self.base_mut().emit_signal("roster_reset", &[]);
                for peer in peers {
                    self.emit_joined(peer);
                }
                self.base_mut().emit_signal("roster_complete", &[]);
            }
            PresenceInbound::AvatarJoined {
                local_id,
                avatar_id,
                did,
                display_name,
            } => {
                self.roster.joined(local_id, &avatar_id);
                self.emit_joined(Peer {
                    avatar_id,
                    did,
                    display_name,
                });
            }
            PresenceInbound::AvatarLeft { avatar_id } => {
                self.roster.left(&avatar_id);
                self.base_mut()
                    .emit_signal("avatar_left", &[Variant::from(GString::from(avatar_id))]);
            }
            PresenceInbound::Pose(batch) => self.emit_batch(&batch),
            PresenceInbound::Participants(participants) => {
                let json = serde_json::to_string(&participants).unwrap_or_else(|_| "[]".into());
                self.base_mut().emit_signal(
                    "participants_changed",
                    &[Variant::from(GString::from(json))],
                );
            }
            PresenceInbound::Kicked(reason) => {
                self.base_mut().emit_signal(
                    "presence_kicked",
                    &[
                        Variant::from(i64::from(reason.code)),
                        Variant::from(GString::from(reason.text)),
                    ],
                );
            }
        }
    }

    fn emit_joined(&mut self, peer: Peer) {
        self.base_mut().emit_signal(
            "avatar_joined",
            &[
                Variant::from(GString::from(peer.did)),
                Variant::from(GString::from(peer.display_name)),
                Variant::from(GString::from(peer.avatar_id)),
            ],
        );
    }

    fn emit_batch(&mut self, batch: &SiblingBatch) {
        for pose in &batch.poses {
            let avatar_id = self
                .roster
                .avatar(pose.local_id)
                .map(str::to_owned)
                .unwrap_or_else(|| pose.local_id.to_string());
            let head = &pose.frame.head;
            let pos = Vector3::new(head.position[0], head.position[1], head.position[2]);
            let q = head.rotation;
            // Articulated hands: forward decoded left/right transforms so remote
            // avatars render real hand poses. Absent hands send identity + the
            // has_* flag false, which the avatar script treats as "no hand".
            let (has_left, left_pos, left_rot) = hand_signal_parts(&pose.frame.left_hand);
            let (has_right, right_pos, right_rot) = hand_signal_parts(&pose.frame.right_hand);
            self.base_mut().emit_signal(
                "avatar_pose_updated",
                &[
                    Variant::from(GString::from(avatar_id)),
                    Variant::from(pos),
                    Variant::from(Quaternion::new(q[0], q[1], q[2], q[3])),
                    Variant::from(has_left),
                    Variant::from(has_right),
                    Variant::from(left_pos),
                    Variant::from(left_rot),
                    Variant::from(right_pos),
                    Variant::from(right_rot),
                ],
            );
        }
    }
}

/// Flatten an optional hand transform into the `(has, pos, rot)` triple the
/// `avatar_pose_updated` signal carries. `None` → identity + `false`.
#[cfg(not(test))]
fn hand_signal_parts(hand: &Option<Transform>) -> (bool, Vector3, Quaternion) {
    match hand {
        Some(t) => (
            true,
            Vector3::new(t.position[0], t.position[1], t.position[2]),
            Quaternion::new(t.rotation[0], t.rotation[1], t.rotation[2], t.rotation[3]),
        ),
        None => (false, Vector3::ZERO, Quaternion::new(0.0, 0.0, 0.0, 1.0)),
    }
}

#[cfg(not(test))]
fn transform_of(pos: Vector3, rot: Quaternion) -> Transform {
    Transform {
        position: [pos.x, pos.y, pos.z],
        rotation: [rot.x, rot.y, rot.z, rot.w],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::fakes::{FakeSigner, FakeWsTransport};

    const ADDRESS: &str = "http://192.0.2.7:4000/ws/presence";

    fn sample_room() -> RoomId {
        RoomId::parse("urn:visionclaw:room:sha256-12-deadbeefcafe").unwrap()
    }

    fn challenge_json() -> String {
        serde_json::json!({
            "type": "challenge",
            "nonce": "00".repeat(32),
            "ts": 1_700_000_000_000_000u64,
            "sign_in": "nip98"
        })
        .to_string()
    }

    fn joined_json(avatar_hex: &str) -> String {
        serde_json::json!({
            "type": "joined",
            "room_id": sample_room().as_str(),
            "avatar_id": format!("urn:visionclaw:avatar:{avatar_hex}"),
            "members": []
        })
        .to_string()
    }

    fn member(hex_digit: &str, local_id: u32) -> MemberDescriptor {
        MemberDescriptor {
            did: format!("did:nostr:{}", hex_digit.repeat(64)),
            display_name: format!("member {hex_digit}"),
            model_uri: None,
            local_id: Some(local_id),
        }
    }

    #[test]
    fn a_late_joiner_is_told_of_everyone_but_themself() {
        let own = format!("urn:visionclaw:avatar:{}", "a".repeat(64));
        let mut roster = Roster::default();
        let mut malformed = member("d", 9);
        malformed.did = "did:web:example".into();
        let members = [member("b", 1), member("a", 3), malformed, member("c", 2)];
        let peers = roster.start(&own, &members);
        let names: Vec<_> = peers.iter().map(|p| p.display_name.as_str()).collect();
        assert_eq!(names, ["member b", "member c"]);
        assert_eq!(roster.avatar(1), Some(peers[0].avatar_id.as_str()));
        assert_eq!(roster.avatar(3), None, "one's own pose is nobody's");
    }

    #[test]
    fn a_new_session_keeps_nobody_from_the_last() {
        let own = format!("urn:visionclaw:avatar:{}", "a".repeat(64));
        let mut roster = Roster::default();
        roster.start(&own, &[member("b", 1), member("c", 2)]);
        // Ids are given out afresh, so an old one may now be someone else's.
        let peers = roster.start(&own, &[member("c", 1)]);
        assert_eq!(peers.len(), 1);
        assert_eq!(roster.avatar(1), Some(peers[0].avatar_id.as_str()));
        assert_eq!(roster.avatar(2), None);
        roster.left(&peers[0].avatar_id);
        assert_eq!(roster.avatar(1), None);
    }

    #[tokio::test]
    async fn handshake_challenge_auth_joined() {
        let (transport, inbox) = FakeWsTransport::new();
        let transport = Arc::new(transport);
        let signer = Arc::new(FakeSigner::new());
        let avatar_hex = signer.pubkey_hex();
        let mut client =
            PresenceClient::new(transport.clone(), signer, sample_room(), ADDRESS.into());

        inbox.send(WsMessage::Text(challenge_json())).await.unwrap();
        inbox
            .send(WsMessage::Text(joined_json(&avatar_hex)))
            .await
            .unwrap();

        let state = client.handshake("alice".into(), None).await.unwrap();
        assert_eq!(
            state.avatar_id,
            format!("urn:visionclaw:avatar:{avatar_hex}")
        );
        assert!(client.avatar_id().is_some());

        let sent = transport.sent_text.lock().unwrap();
        assert_eq!(sent.len(), 1);
        let v: serde_json::Value = serde_json::from_str(&sent[0]).unwrap();
        assert_eq!(v["type"], "auth");
        assert_eq!(v["room_id"], sample_room().as_str());
        let zeros = "00".repeat(32);
        assert_eq!(v["event"], format!("{ADDRESS} {} {zeros}", sample_room()));
        assert_eq!(v["metadata"]["display_name"], "alice");
        assert!(v["metadata"]["model_uri"].is_null());
    }

    #[tokio::test]
    async fn a_refused_entry_says_why() {
        let (transport, inbox) = FakeWsTransport::new();
        let signer = Arc::new(FakeSigner::new());
        let mut client =
            PresenceClient::new(Arc::new(transport), signer, sample_room(), ADDRESS.into());
        let reason = CloseReason {
            code: 4403,
            text: "not admitted to this room".into(),
        };
        inbox.send(WsMessage::Text(challenge_json())).await.unwrap();
        inbox
            .send(WsMessage::Close(Some(reason.clone())))
            .await
            .unwrap();
        match client.handshake("alice".into(), None).await {
            Err(PresenceError::Closed(why)) => assert_eq!(why, reason),
            other => panic!("expected the server's reason, got {other:?}"),
        }
    }

    /// Whatever else a server says, one that does not ask for the event is sent nothing: what it
    /// wants could be used at any other server.
    #[tokio::test]
    async fn a_server_that_is_too_old_is_told_nothing() {
        let zeros = "00".repeat(32);
        for challenge in [
            serde_json::json!({ "type": "challenge", "nonce": zeros, "ts": 1 }),
            serde_json::json!({ "type": "challenge", "nonce": zeros, "ts": 1, "sign_in": null }),
            serde_json::json!({ "type": "challenge", "nonce": zeros, "ts": 1, "sign_in": "raw" }),
            serde_json::json!({ "type": "challenge", "nonce": zeros, "ts": 1, "v": 2,
                "address": "http://honest.example", "message": "sign the nonce" }),
        ] {
            let (transport, inbox) = FakeWsTransport::new();
            let transport = Arc::new(transport);
            let signer = Arc::new(FakeSigner::new());
            let mut client =
                PresenceClient::new(transport.clone(), signer, sample_room(), ADDRESS.into());
            let known = challenge["sign_in"] == "raw";
            inbox
                .send(WsMessage::Text(challenge.to_string()))
                .await
                .unwrap();
            // A headset that answered would wait for more; fail rather than hang.
            let answer = client.handshake("alice".into(), None);
            let err = tokio::time::timeout(std::time::Duration::from_secs(5), answer)
                .await
                .expect("it gives up at once")
                .unwrap_err();
            assert_eq!(matches!(err, PresenceError::OldServer), !known, "{err}");
            assert!(transport.sent_text.lock().unwrap().is_empty());
            assert!(transport.sent_binary.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn handshake_rejects_non_challenge_first() {
        let (transport, inbox) = FakeWsTransport::new();
        let transport = Arc::new(transport);
        let signer = Arc::new(FakeSigner::new());
        let mut client = PresenceClient::new(transport, signer, sample_room(), ADDRESS.into());

        inbox
            .send(WsMessage::Text(joined_json(&"a".repeat(64))))
            .await
            .unwrap();
        let err = client.handshake("alice".into(), None).await.unwrap_err();
        assert!(matches!(err, PresenceError::Protocol(_)));
    }

    #[tokio::test]
    async fn handshake_binary_first_errors() {
        let (transport, inbox) = FakeWsTransport::new();
        let transport = Arc::new(transport);
        let signer = Arc::new(FakeSigner::new());
        let mut client = PresenceClient::new(transport, signer, sample_room(), ADDRESS.into());
        inbox.send(WsMessage::Binary(vec![0x43, 0])).await.unwrap();
        let err = client.handshake("alice".into(), None).await.unwrap_err();
        assert!(matches!(err, PresenceError::Protocol(_)));
    }

    #[tokio::test]
    async fn send_pose_before_handshake_errors() {
        let (transport, _inbox) = FakeWsTransport::new();
        let client = PresenceClient::new(
            Arc::new(transport),
            Arc::new(FakeSigner::new()),
            sample_room(),
            ADDRESS.into(),
        );
        let frame = PoseFrame {
            timestamp_us: 1,
            head: Transform::identity(),
            left_hand: None,
            right_hand: None,
        };
        let err = client.send_pose(&frame).await.unwrap_err();
        assert!(matches!(err, PresenceError::Protocol(_)));
    }

    #[tokio::test]
    async fn send_pose_after_handshake_writes_0x43() {
        let (transport, inbox) = FakeWsTransport::new();
        let transport = Arc::new(transport);
        let signer = Arc::new(FakeSigner::new());
        let avatar_hex = signer.pubkey_hex();
        let mut client =
            PresenceClient::new(transport.clone(), signer, sample_room(), ADDRESS.into());

        inbox.send(WsMessage::Text(challenge_json())).await.unwrap();
        inbox
            .send(WsMessage::Text(joined_json(&avatar_hex)))
            .await
            .unwrap();
        client.handshake("alice".into(), None).await.unwrap();

        let frame = PoseFrame {
            timestamp_us: 9000,
            head: Transform {
                position: [1.0, 2.0, 3.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
            },
            left_hand: None,
            right_hand: None,
        };
        client.send_pose(&frame).await.unwrap();
        let sent = transport.sent_binary.lock().unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0][0], OPCODE_AVATAR_POSE);
    }

    fn build_sibling(poses: &[(u32, PoseFrame)]) -> Vec<u8> {
        let mut out = vec![OPCODE_AVATAR_POSE];
        out.extend_from_slice(&7u64.to_le_bytes()); // broadcast_seq
        out.extend_from_slice(&0xAABBCCDDu32.to_le_bytes()); // room_id
        out.extend_from_slice(&(poses.len() as u16).to_le_bytes());
        for (local_id, f) in poses {
            out.extend_from_slice(&local_id.to_le_bytes());
            out.extend_from_slice(&f.timestamp_us.to_le_bytes());
            let mut mask = SLOT_HEAD;
            if f.left_hand.is_some() {
                mask |= SLOT_LEFT;
            }
            if f.right_hand.is_some() {
                mask |= SLOT_RIGHT;
            }
            out.push(mask);
            push_transform(&mut out, &f.head);
            if let Some(t) = &f.left_hand {
                push_transform(&mut out, t);
            }
            if let Some(t) = &f.right_hand {
                push_transform(&mut out, t);
            }
        }
        out
    }

    fn push_transform(out: &mut Vec<u8>, t: &Transform) {
        for v in t.position {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in t.rotation {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }

    #[test]
    fn sibling_single_head_only() {
        let frame = PoseFrame {
            timestamp_us: 42,
            head: Transform {
                position: [1.0, 2.0, 3.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
            },
            left_hand: None,
            right_hand: None,
        };
        let bytes = build_sibling(&[(5, frame.clone())]);
        let batch = decode_sibling_frame(&bytes).unwrap();
        assert_eq!(batch.broadcast_seq, 7);
        assert_eq!(batch.room_id_u32, 0xAABBCCDD);
        assert_eq!(batch.poses.len(), 1);
        assert_eq!(batch.poses[0].local_id, 5);
        assert_eq!(batch.poses[0].frame, frame);
    }

    #[test]
    fn sibling_multi_user_mixed_masks() {
        let t = Transform {
            position: [0.5, 1.7, -0.3],
            rotation: [0.0, 0.0, 0.0, 1.0],
        };
        let a = PoseFrame {
            timestamp_us: 1,
            head: t,
            left_hand: Some(t),
            right_hand: None,
        };
        let b = PoseFrame {
            timestamp_us: 2,
            head: t,
            left_hand: Some(t),
            right_hand: Some(t),
        };
        let bytes = build_sibling(&[(1, a.clone()), (2, b.clone())]);
        let batch = decode_sibling_frame(&bytes).unwrap();
        assert_eq!(batch.poses.len(), 2);
        assert_eq!(batch.poses[0].frame, a);
        assert_eq!(batch.poses[1].frame, b);
    }

    #[test]
    fn sibling_zero_users() {
        let bytes = build_sibling(&[]);
        let batch = decode_sibling_frame(&bytes).unwrap();
        assert!(batch.poses.is_empty());
    }

    #[test]
    fn sibling_rejects_bad_opcode() {
        let mut bytes = build_sibling(&[]);
        bytes[0] = 0x42;
        assert!(matches!(
            decode_sibling_frame(&bytes),
            Err(PresenceError::Protocol(_))
        ));
    }

    #[test]
    fn sibling_rejects_truncated() {
        let frame = PoseFrame {
            timestamp_us: 1,
            head: Transform::identity(),
            left_hand: None,
            right_hand: None,
        };
        let bytes = build_sibling(&[(1, frame)]);
        let truncated = &bytes[..bytes.len() - 10];
        assert!(matches!(
            decode_sibling_frame(truncated),
            Err(PresenceError::Protocol(_))
        ));
    }

    #[test]
    fn sibling_drops_pose_with_nan_head() {
        let bad = PoseFrame {
            timestamp_us: 1,
            head: Transform {
                position: [f32::NAN, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
            },
            left_hand: None,
            right_hand: None,
        };
        let good = PoseFrame {
            timestamp_us: 2,
            head: Transform {
                position: [1.0, 2.0, 3.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
            },
            left_hand: None,
            right_hand: None,
        };
        let bytes = build_sibling(&[(1, bad), (2, good.clone())]);
        let batch = decode_sibling_frame(&bytes).unwrap();
        assert_eq!(batch.poses.len(), 1, "NaN-head pose must be dropped");
        assert_eq!(batch.poses[0].local_id, 2);
    }

    #[test]
    fn sibling_drops_head_beyond_world_limit() {
        let frame = PoseFrame {
            timestamp_us: 1,
            head: Transform {
                position: [POSE_LIMIT_M * 2.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
            },
            left_hand: None,
            right_hand: None,
        };
        let bytes = build_sibling(&[(1, frame)]);
        assert!(decode_sibling_frame(&bytes).unwrap().poses.is_empty());
    }

    #[test]
    fn sibling_clamps_head_position() {
        let frame = PoseFrame {
            timestamp_us: 1,
            head: Transform {
                position: [POSE_CLAMP_M + 100.0, -5000.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
            },
            left_hand: None,
            right_hand: None,
        };
        let bytes = build_sibling(&[(1, frame)]);
        let batch = decode_sibling_frame(&bytes).unwrap();
        assert_eq!(batch.poses[0].frame.head.position[0], POSE_CLAMP_M);
        assert_eq!(batch.poses[0].frame.head.position[1], -POSE_CLAMP_M);
    }

    #[test]
    fn sibling_renormalises_nonunit_head_quaternion() {
        let frame = PoseFrame {
            timestamp_us: 1,
            head: Transform {
                position: [0.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 2.0], // norm 2, well outside tolerance
            },
            left_hand: None,
            right_hand: None,
        };
        let bytes = build_sibling(&[(1, frame)]);
        let batch = decode_sibling_frame(&bytes).unwrap();
        let q = batch.poses[0].frame.head.rotation;
        let norm = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
        assert!((norm - 1.0).abs() < 1e-4, "quaternion must be renormalised");
        assert!((q[3] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn sibling_drops_pose_with_degenerate_head_quaternion() {
        let frame = PoseFrame {
            timestamp_us: 1,
            head: Transform {
                position: [0.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 0.0], // zero quaternion → no valid basis
            },
            left_hand: None,
            right_hand: None,
        };
        let bytes = build_sibling(&[(1, frame)]);
        assert!(decode_sibling_frame(&bytes).unwrap().poses.is_empty());
    }

    #[test]
    fn sibling_drops_bad_hand_but_keeps_pose() {
        let bad_hand = Transform {
            position: [f32::INFINITY, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
        };
        let frame = PoseFrame {
            timestamp_us: 1,
            head: Transform {
                position: [1.0, 1.0, 1.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
            },
            left_hand: Some(bad_hand),
            right_hand: None,
        };
        let bytes = build_sibling(&[(1, frame)]);
        let batch = decode_sibling_frame(&bytes).unwrap();
        assert_eq!(batch.poses.len(), 1, "valid head keeps the pose");
        assert!(
            batch.poses[0].frame.left_hand.is_none(),
            "invalid hand must be dropped to None"
        );
    }

    #[test]
    fn decode_nonce_roundtrip() {
        let n = decode_nonce(&"ab".repeat(32)).unwrap();
        assert_eq!(n, [0xab; 32]);
    }

    #[test]
    fn decode_nonce_wrong_len() {
        assert!(decode_nonce("abcd").is_err());
        assert!(decode_nonce("zz").is_err());
    }

    #[test]
    fn server_message_parses_room_events() {
        let j: ServerMessage = serde_json::from_str(
            r#"{"type":"avatar_joined","avatar_id":"urn:visionclaw:avatar:aa","did":"did:nostr:bb","display_name":"bob","local_id":4}"#,
        )
        .unwrap();
        assert_eq!(
            j,
            ServerMessage::AvatarJoined {
                avatar_id: "urn:visionclaw:avatar:aa".into(),
                did: "did:nostr:bb".into(),
                display_name: "bob".into(),
                local_id: Some(4),
            }
        );
        let l: ServerMessage = serde_json::from_str(
            r#"{"type":"avatar_left","avatar_id":"urn:visionclaw:avatar:aa"}"#,
        )
        .unwrap();
        assert_eq!(
            l,
            ServerMessage::AvatarLeft {
                avatar_id: "urn:visionclaw:avatar:aa".into(),
                did: None,
            }
        );
    }

    #[test]
    fn into_avatar_metadata_valid() {
        let member = MemberDescriptor {
            did: format!("did:nostr:{}", "b".repeat(64)),
            display_name: "bob".into(),
            model_uri: Some("https://example.com/model.glb".into()),
            local_id: Some(3),
        };
        let meta = into_avatar_metadata(&member).unwrap();
        assert_eq!(meta.display_name, "bob");
        assert_eq!(meta.model_uri, Some("https://example.com/model.glb".into()));
    }

    #[test]
    fn into_avatar_metadata_bad_did() {
        let member = MemberDescriptor {
            did: "not-a-did".into(),
            display_name: "evil".into(),
            model_uri: None,
            local_id: None,
        };
        assert!(matches!(
            into_avatar_metadata(&member),
            Err(PresenceError::Protocol(_))
        ));
    }
}
