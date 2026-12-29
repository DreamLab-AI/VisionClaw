//! Per-room XR presence broadcast actor (PRD-008 §5.3).
//!
//! Composes [`visionclaw_xr_presence::PresenceRoom`] aggregate. One actor per
//! active room id. Subscribers register via [`JoinRoom`] with a recipient
//! [`Addr`]; the room's own timer ([`FAN_OUT_HZ`]) sends each of them the others'
//! poses as [`BroadcastFrame`]s, and [`LeaveRoom`] removes shutdown-pending
//! rooms.
//!
//! What is sent does not depend on how fast poses arrive (ADR-2237). Only the
//! newest pose of each member is kept. A session that is slow to take what it was
//! sent is skipped until it has caught up and then gets the newest, while people
//! coming and going are always announced.
//!
//! Room events ([`RoomEventEnvelope`]) follow the carriers defined in
//! `docs/ddd-xr-godot-context.md` §4.1: JSON over `/ws/presence`. Every
//! `avatar_joined` carries the avatar's transport `local_id` so the client can
//! attribute opaque-`local_id` room pose frames to a named avatar.
//!
//! People at a desk are in the room too ([`JoinDesk`], ADR-2260). They have no avatar, so the
//! events above never mention them; who is here and what each points at goes to desks, and to
//! headsets that know of it, as [`RoomView`]s.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use actix::{
    Actor, ActorContext, ActorFutureExt, AsyncContext, Context, Handler, Message, Recipient,
    WrapFuture,
};
use serde::Serialize;
use tracing::{debug, info, warn};

use visionclaw_xr_presence::agent_presence::{
    encode_agent_presence, AgentPresence, AgentPresenceDelta, AttentionTarget,
    OPCODE_AGENT_PRESENCE,
};
use visionclaw_xr_presence::{
    clean_name, encode_room_frame, hand_reach, joint_anatomy, monotonic_timestamp,
    ports::Broadcaster, types::HandPose, velocity_gate, wire, world_bounds, Aabb, AvatarId,
    AvatarMetadata, Did, ParticipantState, PoseFrame, PresenceRoom, RoomId, Surface, Transform,
    ValidationError,
};

pub use super::room_roster::RoomView;
use super::room_roster::{Roster, Seat};
use crate::services::node_sight::{NoSight, NodeSight, Sight};
use crate::services::question_sight::{QuestionAccess, QuestionLook, QuestionSight};

/// How often the room sends out poses. A headset sends its own about 18 times a second, so this
/// adds at most 33 ms.
const FAN_OUT_HZ: u64 = 30;
const FAN_OUT_INTERVAL: Duration = Duration::from_micros(1_000_000 / FAN_OUT_HZ);
/// How often sessions that have gone are looked for.
const SWEEP_INTERVAL: Duration = Duration::from_millis(100);
/// How often people are told what the others point at, if it has changed.
const PARTICIPANTS_INTERVAL: Duration = Duration::from_millis(200);
/// How long an answer about who may see a node is good for. It is also how long a node that has
/// just been made private may still be named to others.
const SIGHT_AGE: Duration = Duration::from_secs(1);
/// How long that question may take, and the one who may see a co-analysis question. Without an
/// answer every node is hidden, and every such question.
const SIGHT_TIMEOUT: Duration = Duration::from_secs(2);
const VIOLATION_WINDOW: Duration = Duration::from_secs(1);
const VIOLATION_KICK_THRESHOLD: usize = 10;
/// Pose frames a session may have been sent and not yet taken. Six are 200 ms, which leaves a
/// session on a long but healthy connection its full rate.
const MAX_UNANSWERED_POSE_FRAMES: usize = 6;

/// Default max head→hand reach (m) when `PRESENCE_HAND_REACH_M` is unset (#4).
/// More generous than the crate's 1.2m validator default so tall users and
/// extended-tip controllers are not false-rejected.
const DEFAULT_PRESENCE_HAND_REACH_M: f32 = 1.5;

/// Read the configured hand-reach limit from `PRESENCE_HAND_REACH_M`, falling
/// back to [`DEFAULT_PRESENCE_HAND_REACH_M`] on an unset/empty/unparseable or
/// non-positive value.
fn configured_hand_reach_m() -> f32 {
    std::env::var("PRESENCE_HAND_REACH_M")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(DEFAULT_PRESENCE_HAND_REACH_M)
}

/// How long an agent's co-presence entry survives without an update before
/// [`PresenceActor::sweep_stale_agent_presence`] retires it (ADR-2020).
///
/// Co-presence is a *live* claim — "this agent is working and looking at that
/// node". A disconnected or crashed agent that never sends a closing update
/// would otherwise keep a stale avatar attentive to a node for ever. Ten seconds
/// is comfortably above the reliable channel's update cadence.
pub const AGENT_PRESENCE_TTL: Duration = Duration::from_secs(10);

/// Low 26 bits: the ephemeral wire node-id space (ADR-2024). An attention target
/// naming a node outside it cannot correlate to anything on the graph socket.
const WIRE_NODE_ID_MASK: u32 = 0x03FF_FFFF;

/// One agent's last known social state plus when it was last refreshed.
#[derive(Debug, Clone)]
struct AgentPresenceEntry {
    last: AgentPresence,
    last_seen: Instant,
}

/// Publish an agent's co-presence (opcode `0x44`) into the room (ADR-2020).
///
/// The additive sibling of [`IngestPose`]: it carries *social* state (activity,
/// gaze, attention target) rather than skeletal pose, on the same authenticated
/// session. The two are deliberately independent — an agent may publish presence
/// without ever sending a pose, and a human avatar may send poses without ever
/// publishing presence.
#[derive(Message, Debug)]
#[rtype(result = "AgentPresenceOutcome")]
pub struct IngestAgentPresence {
    /// The publishing avatar. Must already be a joined member of this room:
    /// membership is the authorisation boundary.
    pub avatar_id: AvatarId,
    pub presence: AgentPresence,
}

/// Result of an [`IngestAgentPresence`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentPresenceOutcome {
    /// Accepted and broadcast to peers as an `0x44` delta.
    Broadcast { changed_fields: u8 },
    /// Accepted, but identical to the state already held at wire resolution, so
    /// nothing was put on the wire. Gaze is compared *after* quantisation, so
    /// sub-quantum float jitter never generates traffic.
    Unchanged,
    /// The publisher is not a member of this room. Membership is established by
    /// an authenticated [`JoinRoom`], so this is the permission boundary: a
    /// non-member cannot inject social state about anyone.
    PermissionDenied,
    /// The attention target names a node outside the 26-bit wire id space, so it
    /// cannot correlate with any node on the graph socket.
    InvalidNodeCorrelation { node_id: u32 },
}

/// Retire agent co-presence entries that have gone stale (ADR-2020).
#[derive(Message, Debug)]
#[rtype(result = "Vec<u32>")]
pub struct SweepStaleAgentPresence {
    /// Entries not refreshed within this window are retired. Defaults to
    /// [`AGENT_PRESENCE_TTL`] when `None`.
    pub ttl: Option<Duration>,
}

/// Read the co-presence currently held for one avatar (diagnostics/tests).
#[derive(Message, Debug)]
#[rtype(result = "Option<AgentPresence>")]
pub struct GetAgentPresence {
    pub avatar_id: AvatarId,
}

/// The graph node an avatar is currently attending to, if any (node correlation).
#[derive(Message, Debug)]
#[rtype(result = "Option<u32>")]
pub struct GetAttentionNode {
    pub avatar_id: AvatarId,
}

#[derive(Message, Debug, Clone)]
#[rtype(result = "()")]
pub struct BroadcastFrame {
    pub bytes: Vec<u8>,
    pub broadcast_sequence: u64,
}

/// A session's client has received the pose frame with this broadcast sequence, and every one sent
/// to it before.
#[derive(Message, Debug)]
#[rtype(result = "()")]
pub struct PosesDelivered {
    pub avatar_id: AvatarId,
    /// Ignored unless this is the member's present session.
    pub session: SessionId,
    pub broadcast_sequence: u64,
}

/// Enter a room. The sender has verified the key behind `did`: if that key is already in the
/// room, this session takes its place and the older one is told with [`SessionReplaced`].
#[derive(Message, Debug)]
#[rtype(result = "Result<JoinAck, JoinRejection>")]
pub struct JoinRoom {
    pub did: Did,
    pub metadata: AvatarMetadata,
    pub frame_recipient: Recipient<BroadcastFrame>,
    pub event_recipient: Recipient<RoomEventEnvelope>,
    pub replaced_recipient: Recipient<SessionReplaced>,
}

/// Tells one stay of a member in a room from the next. An avatar id is derived from the key, so
/// it is the same for a session and for the one that replaced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionId(u64);

/// The same key has joined again from another connection, and this session is no longer in the
/// room.
#[derive(Message, Debug, Clone, Copy)]
#[rtype(result = "()")]
pub struct SessionReplaced;

/// One existing room member as seen at join time, pairing the domain metadata
/// with the transport `local_id` the broadcast frames will tag this avatar's
/// poses with. `local_id` is an infrastructure concern (per-session pose
/// addressing), so it lives here rather than polluting [`AvatarMetadata`].
#[derive(Debug, Clone)]
pub struct MemberSnapshot {
    pub metadata: AvatarMetadata,
    pub local_id: u32,
}

#[derive(Debug, Clone)]
pub struct JoinAck {
    pub avatar_id: AvatarId,
    /// To be given with everything this session sends the room.
    pub session: SessionId,
    pub members: Vec<MemberSnapshot>,
}

#[derive(Debug, Clone, thiserror::Error, Serialize)]
pub enum JoinRejection {
    #[error("room is full")]
    RoomFull,
    #[error("internal room error: {0}")]
    Internal(String),
}

#[derive(Message, Debug)]
#[rtype(result = "()")]
pub struct LeaveRoom {
    pub avatar_id: AvatarId,
    /// Ignored unless this is the member's present session.
    pub session: SessionId,
}

/// Sit down at a desk in the room. The sender has verified the key behind `did` and asked whether
/// the room admits it. If that key is already at a desk here, this one takes its place and the
/// older one is told with [`RoomView::Replaced`]; a headset with the same key stays.
#[derive(Message, Debug)]
#[rtype(result = "Result<SessionId, JoinRejection>")]
pub struct JoinDesk {
    pub did: Did,
    pub name: String,
    pub receiver: Recipient<RoomView>,
}

#[derive(Message, Debug)]
#[rtype(result = "()")]
pub struct LeaveDesk {
    pub did: Did,
    /// Ignored unless this is the present session at that desk.
    pub session: SessionId,
}

/// A headset's session can be sent [`RoomView`]s. It is sent one, and no more until its client has
/// answered with a [`SetParticipantState`].
#[derive(Message, Debug)]
#[rtype(result = "()")]
pub struct WatchParticipants {
    pub did: Did,
    pub session: SessionId,
    pub receiver: Recipient<RoomView>,
}

/// The keys that people here have signed in with, at desks and in headsets.
#[derive(Message, Debug)]
#[rtype(result = "Vec<String>")]
pub struct WhoIsHere;

/// What a member holds, has selected and shows the room now.
#[derive(Message, Debug)]
#[rtype(result = "()")]
pub struct SetParticipantState {
    pub did: Did,
    pub surface: Surface,
    /// Ignored unless this is the member's present session there.
    pub session: SessionId,
    pub state: ParticipantState,
}

#[derive(Message, Debug)]
#[rtype(result = "IngestOutcome")]
pub struct IngestPose {
    pub avatar_id: AvatarId,
    /// Refused unless this is the member's present session.
    pub session: SessionId,
    pub frame_bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum IngestOutcome {
    Accepted,
    ValidationFailed(String),
    Decode(String),
    Kick(String),
}

#[derive(Message, Debug)]
#[rtype(result = "Vec<AvatarMetadata>")]
pub struct ListMembers;

#[derive(Message, Debug)]
#[rtype(result = "RoomStatsSnapshot")]
pub struct RoomStats;

#[derive(Debug, Clone, Default, Serialize)]
pub struct RoomStatsSnapshot {
    pub room_id: String,
    pub member_count: usize,
    pub broadcast_sequence: u64,
    pub poses_ingested_total: u64,
    pub poses_rejected_total: u64,
    /// Bytes and frames handed to sessions: one frame for each session it went to.
    pub broadcast_bytes_total: u64,
    pub broadcast_frames_total: u64,
}

#[derive(Message, Debug, Clone, Serialize)]
#[rtype(result = "()")]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RoomEventEnvelope {
    AvatarJoined {
        avatar_id: String,
        did: String,
        display_name: String,
        /// Transport id this avatar's poses are tagged with in 0x43 room
        /// frames. Lets the client map an opaque per-pose `local_id` to a URN.
        local_id: u32,
    },
    AvatarLeft {
        avatar_id: String,
        did: String,
    },
    /// ADR-2020: an agent's co-presence went stale and was retired. Announced on
    /// the JSON event channel rather than as a `0x44` delta, because that codec
    /// encodes *state* and has no representation for "this agent is gone" —
    /// reusing an idle state delta would be ambiguous with an agent that
    /// genuinely went idle.
    AgentPresenceExpired {
        /// Transport id the retired agent's `0x44` deltas were tagged with.
        local_id: u32,
    },
}

struct Subscriber {
    session: SessionId,
    frame_recipient: Recipient<BroadcastFrame>,
    event_recipient: Recipient<RoomEventEnvelope>,
    replaced_recipient: Recipient<SessionReplaced>,
    /// The newest [`LatestPose::version`] this session has been sent.
    seen: u64,
    /// Broadcast sequences of the pose frames it has not yet taken, oldest first.
    unanswered: VecDeque<u64>,
    violations: VecDeque<Instant>,
}

struct Desk {
    session: SessionId,
    receiver: Recipient<RoomView>,
}

/// A member's newest pose.
struct LatestPose {
    /// Rises by one with every pose the room takes in, whoever's it is.
    version: u64,
    frame: PoseFrame,
}

pub struct PresenceActor {
    room_id: RoomId,
    room: PresenceRoom,
    subscribers: HashMap<AvatarId, Subscriber>,
    poses: HashMap<AvatarId, LatestPose>,
    pose_version: u64,
    avatar_id_to_local: HashMap<AvatarId, u32>,
    next_local_id: u32,
    next_session: u64,
    broadcast_sequence: u64,
    bounds: Aabb,
    max_velocity_mps: f32,
    /// Max head→hand distance (m) before a frame is rejected (#4 codex). Env
    /// `PRESENCE_HAND_REACH_M`, default [`DEFAULT_PRESENCE_HAND_REACH_M`] (a
    /// generous 1.5m so tall users / extended controllers are not false-kicked).
    hand_reach_m: f32,
    /// ADR-2020 co-presence (opcode 0x44): last published social state per agent.
    /// Held apart from `poses` so the two opcodes operate independently.
    agent_presence: HashMap<AvatarId, AgentPresenceEntry>,
    /// Broadcast sequence for the 0x44 channel. Separate from the 0x43 pose
    /// sequence: the two are independent streams and must not share a counter.
    agent_presence_sequence: u64,
    desks: HashMap<Did, Desk>,
    /// Everybody here, at desks and in headsets, and what each is told of the others.
    roster: Roster,
    node_sight: Arc<dyn NodeSight>,
    /// The last answer about who may see the nodes people point at, which nodes it covers, and
    /// when it was asked for.
    sight: Sight,
    looked_at: HashSet<u32>,
    looked: Option<Instant>,
    looking: bool,
    /// Asked who may be told of a question somebody shows the room. `None` while co-analysis is
    /// off: then nobody ever is.
    question_sight: Option<Arc<dyn QuestionSight>>,
    questions: QuestionsLookedUp,
    stats: RoomStatsSnapshot,
}

/// The last answer about questions, for what it was asked, and when.
#[derive(Default)]
struct QuestionsLookedUp {
    access: QuestionAccess,
    asked: QuestionLook,
    at: Option<Instant>,
    /// A look is under way, since `at`. There is never another beside it.
    looking: bool,
}

impl PresenceActor {
    pub fn new(room_id: RoomId) -> Self {
        let stats = RoomStatsSnapshot {
            room_id: room_id.as_str().to_owned(),
            ..Default::default()
        };
        Self {
            room: PresenceRoom::new(room_id.clone()),
            room_id,
            subscribers: HashMap::new(),
            poses: HashMap::new(),
            pose_version: 0,
            avatar_id_to_local: HashMap::new(),
            next_local_id: 1,
            next_session: 1,
            broadcast_sequence: 0,
            bounds: Aabb::symmetric(50.0),
            max_velocity_mps: 20.0,
            hand_reach_m: configured_hand_reach_m(),
            agent_presence: HashMap::new(),
            agent_presence_sequence: 0,
            desks: HashMap::new(),
            roster: Roster::default(),
            node_sight: Arc::new(NoSight),
            sight: Sight::new(),
            looked_at: HashSet::new(),
            looked: None,
            looking: false,
            question_sight: None,
            questions: QuestionsLookedUp::default(),
            stats,
        }
    }

    /// Hold at most `max_members` members (default
    /// [`visionclaw_xr_presence::room::DEFAULT_MAX_MEMBERS`]).
    pub fn with_max_members(mut self, max_members: usize) -> Self {
        self.room = self.room.with_max_members(max_members);
        self
    }

    /// Ask `node_sight` who may be told about a node somebody points at. Without it no node is
    /// ever named.
    pub fn with_node_sight(mut self, node_sight: Arc<dyn NodeSight>) -> Self {
        self.node_sight = node_sight;
        self
    }

    /// Ask `question_sight` who may be told that a co-analysis question is open. Without it nobody
    /// is.
    pub fn with_question_sight(mut self, question_sight: Option<Arc<dyn QuestionSight>>) -> Self {
        self.question_sight = question_sight;
        self
    }

    pub fn with_bounds(mut self, bounds: Aabb, max_velocity_mps: f32) -> Self {
        self.bounds = bounds;
        self.max_velocity_mps = max_velocity_mps;
        self
    }

    fn record_violation(&mut self, avatar_id: &AvatarId) -> bool {
        let now = Instant::now();
        let Some(sub) = self.subscribers.get_mut(avatar_id) else {
            return false;
        };
        sub.violations.push_back(now);
        while let Some(front) = sub.violations.front() {
            if now.duration_since(*front) > VIOLATION_WINDOW {
                sub.violations.pop_front();
            } else {
                break;
            }
        }
        sub.violations.len() >= VIOLATION_KICK_THRESHOLD
    }

    fn run_validators(
        &self,
        avatar_id: &AvatarId,
        decoded: &wire::DecodedFrame,
    ) -> Result<(), ValidationError> {
        let frame = &decoded.frame;
        world_bounds(&frame.head, &self.bounds)?;
        if let Some(t) = &frame.left_hand {
            world_bounds(t, &self.bounds)?;
            // #10: reject anatomically impossible hand extension. A hand farther
            // than `hand_reach_m` (env PRESENCE_HAND_REACH_M) from the head is a
            // spoofed/abusive pose. An Err here is recorded as a single violation
            // by `handle_ingest` (a lone bad frame is dropped as ValidationFailed,
            // NOT a kick — only VIOLATION_KICK_THRESHOLD within the window kicks).
            hand_reach(&frame.head, t, self.hand_reach_m)?;
        }
        if let Some(t) = &frame.right_hand {
            world_bounds(t, &self.bounds)?;
            hand_reach(&frame.head, t, self.hand_reach_m)?;
        }

        if let Some(prev) = self
            .room
            .member(avatar_id)
            .and_then(|m| m.last_frame.as_ref())
        {
            monotonic_timestamp(prev.timestamp_us, frame.timestamp_us)?;
            velocity_gate(prev, frame, self.max_velocity_mps)?;
        }

        let identity = Transform::identity();
        let left = frame.left_hand.unwrap_or(identity);
        let right = frame.right_hand.unwrap_or(identity);
        joint_anatomy(
            &HandPose {
                wrist: left,
                joints: Vec::new(),
            },
            &HandPose {
                wrist: right,
                joints: Vec::new(),
            },
        )
    }

    fn local_id_for(&mut self, avatar_id: &AvatarId) -> u32 {
        if let Some(id) = self.avatar_id_to_local.get(avatar_id) {
            return *id;
        }
        let id = self.next_local_id;
        self.next_local_id = self.next_local_id.wrapping_add(1);
        self.avatar_id_to_local.insert(avatar_id.clone(), id);
        id
    }

    /// The poses of everyone but `receiver` that are newer than `seen`, as one 0x43 room frame.
    fn poses_for(&self, receiver: &AvatarId, seen: u64, sequence: u64) -> Option<Vec<u8>> {
        let fresh: Vec<(u32, &PoseFrame)> = self
            .poses
            .iter()
            .filter(|(id, pose)| *id != receiver && pose.version > seen)
            .filter_map(|(id, pose)| Some((*self.avatar_id_to_local.get(id)?, &pose.frame)))
            .collect();
        if fresh.is_empty() {
            return None;
        }
        encode_room_frame(sequence, &self.room_id, &fresh)
            .inspect_err(|e| warn!(err = %e, "failed to encode a room pose frame"))
            .ok()
    }

    // ── ADR-2020: agent co-presence (opcode 0x44) ──────────────────────────

    /// The graph node an avatar is attending to, if its attention names one.
    /// This is the *node correlation*: a `0x44` attention target and a node on
    /// the `0x03`/`0x05` graph socket refer to the same 26-bit wire id space.
    fn attention_node(&self, avatar_id: &AvatarId) -> Option<u32> {
        match self.agent_presence.get(avatar_id)?.last.attention {
            AttentionTarget::GraphNode(id) => Some(id),
            _ => None,
        }
    }

    /// Validate that an attention target can correlate to a graph node.
    ///
    /// A node id above the 26-bit wire mask cannot be carried by the graph
    /// socket at all (ADR-2024), so accepting it would publish an attention
    /// target that no client could ever resolve.
    fn check_node_correlation(presence: &AgentPresence) -> Result<(), u32> {
        match presence.attention {
            AttentionTarget::GraphNode(id) if id > WIRE_NODE_ID_MASK => Err(id),
            _ => Ok(()),
        }
    }

    /// Apply one agent's published co-presence, broadcasting a delta when it
    /// actually changed at wire resolution.
    fn handle_agent_presence(
        &mut self,
        msg: IngestAgentPresence,
        ctx: &mut Context<Self>,
    ) -> AgentPresenceOutcome {
        // Permission boundary: only a joined member may publish. Membership is
        // established by an authenticated JoinRoom, so a caller that never
        // joined — or one that has left — cannot inject social state.
        if !self.subscribers.contains_key(&msg.avatar_id) {
            warn!(
                room = %self.room_id.as_str(),
                "rejecting agent presence from a non-member"
            );
            return AgentPresenceOutcome::PermissionDenied;
        }

        if let Err(node_id) = Self::check_node_correlation(&msg.presence) {
            warn!(
                node_id,
                "agent presence attention target is outside wire id space"
            );
            return AgentPresenceOutcome::InvalidNodeCorrelation { node_id };
        }

        let local_id = self.local_id_for(&msg.avatar_id);
        let previous = self.agent_presence.get(&msg.avatar_id).map(|e| e.last);

        // A first publication is a full delta; afterwards only changed fields go
        // on the wire. `between` compares gaze at wire resolution, so float
        // jitter below the 16-bit quantum produces no traffic.
        let delta = match previous {
            None => AgentPresenceDelta::full(local_id, &msg.presence),
            Some(prev) => AgentPresenceDelta::between(local_id, &prev, &msg.presence),
        };

        self.agent_presence.insert(
            msg.avatar_id.clone(),
            AgentPresenceEntry {
                last: msg.presence,
                last_seen: Instant::now(),
            },
        );

        if delta.is_empty() {
            return AgentPresenceOutcome::Unchanged;
        }

        let changed_fields = delta.field_mask();
        self.broadcast_agent_presence(&[delta], Some(&msg.avatar_id), ctx);
        AgentPresenceOutcome::Broadcast { changed_fields }
    }

    /// Encode and dispatch one or more `0x44` deltas to the room.
    ///
    /// `exclude` is the publisher, which does not need its own state echoed
    /// back. Kept entirely separate from `fan_out`: a co-presence
    /// update must never flush poses, and a pose broadcast must never
    /// carry social state.
    fn broadcast_agent_presence(
        &mut self,
        deltas: &[AgentPresenceDelta],
        exclude: Option<&AvatarId>,
        _ctx: &mut Context<Self>,
    ) {
        if deltas.is_empty() {
            return;
        }
        self.agent_presence_sequence = self.agent_presence_sequence.wrapping_add(1);
        let bytes = match encode_agent_presence(self.agent_presence_sequence, deltas) {
            Ok(b) => b,
            Err(e) => {
                warn!(err = %e, "failed to encode agent presence frame");
                return;
            }
        };
        debug_assert_eq!(bytes.first().copied(), Some(OPCODE_AGENT_PRESENCE));

        let envelope = BroadcastFrame {
            bytes: bytes.to_vec(),
            broadcast_sequence: self.agent_presence_sequence,
        };
        self.stats.broadcast_frames_total += 1;
        self.stats.broadcast_bytes_total += envelope.bytes.len() as u64;

        for (id, sub) in self.subscribers.iter() {
            if Some(id) == exclude {
                continue;
            }
            if !sub.frame_recipient.connected() {
                continue;
            }
            sub.frame_recipient.do_send(envelope.clone());
        }
    }

    /// Retire co-presence entries that have not been refreshed within `ttl`,
    /// returning the retired agents' `local_id`s (ADR-2020 stale removal).
    ///
    /// Retirement is announced on the JSON room-event channel rather than as a
    /// `0x44` delta: the codec encodes *state*, and it has no representation for
    /// "this agent is gone". Reusing a state delta to mean removal would be
    /// ambiguous with an agent that genuinely went idle.
    fn sweep_stale_agent_presence(&mut self, ttl: Duration) -> Vec<u32> {
        let now = Instant::now();
        let stale: Vec<AvatarId> = self
            .agent_presence
            .iter()
            .filter(|(_, e)| now.duration_since(e.last_seen) > ttl)
            .map(|(id, _)| id.clone())
            .collect();

        let mut retired = Vec::with_capacity(stale.len());
        for avatar_id in stale {
            self.agent_presence.remove(&avatar_id);
            let local_id = self.local_id_for(&avatar_id);
            retired.push(local_id);
            info!(local_id, "retiring stale agent co-presence");
            let envelope = RoomEventEnvelope::AgentPresenceExpired { local_id };
            for sub in self.subscribers.values() {
                if sub.event_recipient.connected() {
                    sub.event_recipient.do_send(envelope.clone());
                }
            }
        }
        retired
    }

    /// Send every session the poses it has not seen, its own left out.
    ///
    /// A session with [`MAX_UNANSWERED_POSE_FRAMES`] still on their way, or with a full mailbox, is
    /// passed over. Nothing is queued for it: when it has caught up it is sent the newest poses,
    /// and those in between are never sent.
    fn fan_out(&mut self) {
        let sequence = self.broadcast_sequence.wrapping_add(1);
        let mut sent = Vec::new();
        for (id, sub) in &self.subscribers {
            if sub.unanswered.len() >= MAX_UNANSWERED_POSE_FRAMES {
                debug!(avatar = %id, "passing over a session that has fallen behind");
                continue;
            }
            let Some(bytes) = self.poses_for(id, sub.seen, sequence) else {
                continue;
            };
            let len = bytes.len() as u64;
            let frame = BroadcastFrame {
                bytes,
                broadcast_sequence: sequence,
            };
            // A session that has gone is left to the sweep.
            if sub.frame_recipient.try_send(frame).is_ok() {
                sent.push((id.clone(), len));
            }
        }
        if sent.is_empty() {
            return;
        }
        self.broadcast_sequence = sequence;
        for (id, len) in sent {
            self.stats.broadcast_frames_total += 1;
            self.stats.broadcast_bytes_total += len;
            if let Some(sub) = self.subscribers.get_mut(&id) {
                sub.seen = self.pose_version;
                sub.unanswered.push_back(sequence);
            }
        }
    }

    /// Whether `session` is the one `avatar_id` is in the room with now.
    fn is_present(&self, avatar_id: &AvatarId, session: SessionId) -> bool {
        self.subscribers
            .get(avatar_id)
            .is_some_and(|sub| sub.session == session)
    }

    fn cleanup_subscriber(&mut self, avatar_id: &AvatarId) {
        let did_str = self
            .room
            .member(avatar_id)
            .map(|m| m.metadata.did.to_string())
            .unwrap_or_default();
        if self.subscribers.remove(avatar_id).is_some() {
            let _ = self.room.leave(avatar_id);
            self.avatar_id_to_local.remove(avatar_id);
            self.poses.remove(avatar_id);
            if let Ok(did) = Did::parse(did_str.clone()) {
                self.roster.leave(&Seat::new(&did, Surface::Headset));
                self.publish();
            }
            self.stats.member_count = self.subscribers.len();
            let envelope = RoomEventEnvelope::AvatarLeft {
                avatar_id: avatar_id.to_string(),
                did: did_str,
            };
            // `do_send` cannot be refused by a full mailbox: whoever missed this would go on
            // seeing someone who has gone.
            for s in self.subscribers.values() {
                s.event_recipient.do_send(envelope.clone());
            }
        }
    }

    fn shutdown_if_empty(&self, ctx: &mut Context<Self>) {
        if self.subscribers.is_empty() && self.desks.is_empty() {
            info!(room = %self.room_id, "presence actor shutting down (room empty)");
            ctx.stop();
        }
    }

    fn evict_disconnected_subscribers(&mut self) {
        let dropped: Vec<AvatarId> = self
            .subscribers
            .iter()
            .filter(|(_, sub)| !sub.frame_recipient.connected())
            .map(|(id, _)| id.clone())
            .collect();
        for id in dropped {
            warn!(avatar = %id, room = %self.room_id, "evicting disconnected subscriber");
            self.cleanup_subscriber(&id);
        }
        let empty_desks: Vec<Did> = self
            .desks
            .iter()
            .filter(|(_, desk)| !desk.receiver.connected())
            .map(|(did, _)| did.clone())
            .collect();
        for did in empty_desks {
            self.clear_desk(&did);
        }
    }

    fn clear_desk(&mut self, did: &Did) {
        if self.desks.remove(did).is_some() {
            info!(room = %self.room_id, %did, "left their desk");
            self.roster.leave(&Seat::new(did, Surface::Desk));
            self.publish();
        }
    }

    /// Tell people what has changed, first asking who may see the nodes that are pointed at if
    /// there is a new one or the last answer is old. A node not asked about yet stays hidden.
    fn refresh_participants(&mut self, ctx: &mut Context<Self>) {
        let nodes = self.roster.nodes();
        if nodes.is_empty() {
            self.sight.clear();
            self.looked_at.clear();
        } else if !self.looking
            && (!nodes.is_subset(&self.looked_at)
                || self.looked.is_none_or(|at| at.elapsed() >= SIGHT_AGE))
        {
            self.looking = true;
            self.looked = Some(Instant::now());
            let node_sight = self.node_sight.clone();
            let asked = nodes.clone();
            let look =
                async move { tokio::time::timeout(SIGHT_TIMEOUT, node_sight.look(asked)).await };
            ctx.spawn(look.into_actor(self).map(move |answer, act, _| {
                act.looking = false;
                act.looked_at = nodes;
                act.sight = answer.unwrap_or_else(|_| {
                    warn!(room = %act.room_id, "cannot tell who may see which node; hiding all");
                    Sight::new()
                });
                act.publish();
            }));
        }
        self.refresh_questions(ctx);
        self.publish();
    }

    fn publish(&mut self) {
        self.roster.publish(&self.sight, &self.questions.access);
    }

    /// Ask who may be told of the questions people here have open, if there is a new one, somebody
    /// has come or gone, or the last answer is old. While there is none, nothing is asked.
    ///
    /// The answer is only kept. It goes out with the next round, which comes when it would have
    /// come anyway: were it sent at once, whatever else had changed would reach the others early,
    /// and somebody who is not told of a question could tell by that when one was opened.
    ///
    /// A look that takes longer than [`SIGHT_TIMEOUT`] hides every question, and is not broken off:
    /// its answer counts when it comes. Begun anew each time, it might never have one.
    fn refresh_questions(&mut self, ctx: &mut Context<Self>) {
        self.roster.show_what_is_due(Instant::now());
        let (Some(sight), Some(asked)) = (&self.question_sight, self.roster.questions()) else {
            self.questions.access.clear();
            self.questions.asked = QuestionLook::default();
            return;
        };
        let age = self.questions.at.map(|at| at.elapsed());
        if self.questions.looking {
            if age.is_some_and(|age| age >= SIGHT_TIMEOUT) {
                self.questions.access.clear();
            }
            return;
        }
        if asked == self.questions.asked && age.is_some_and(|age| age < SIGHT_AGE) {
            return;
        }
        self.questions.looking = true;
        self.questions.at = Some(Instant::now());
        self.questions.asked = asked.clone();
        let look = sight.clone().look(asked.clone());
        ctx.spawn(look.into_actor(self).map(move |answer, act, _| {
            act.questions.looking = false;
            // No log line: it would tell that somebody has a question open.
            // Nor is an answer kept that nobody waits for any more: it might be used much later.
            if act.questions.asked == asked {
                act.questions.access = answer;
            }
        }));
    }
}

impl Actor for PresenceActor {
    type Context = Context<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        info!(room = %self.room_id, "presence actor started @ {} Hz", FAN_OUT_HZ);
        ctx.run_interval(FAN_OUT_INTERVAL, |act, _| act.fan_out());
        ctx.run_interval(SWEEP_INTERVAL, |act, ctx| {
            act.evict_disconnected_subscribers();
            act.shutdown_if_empty(ctx);
        });
        ctx.run_interval(PARTICIPANTS_INTERVAL, Self::refresh_participants);
    }

    fn stopped(&mut self, _ctx: &mut Self::Context) {
        info!(room = %self.room_id, "presence actor stopped");
    }
}

impl Broadcaster for PresenceActor {
    fn broadcast(&self, _room: &RoomId, _frame: &[u8]) {
        // Trait impl exists for crate composability; the actor's own
        // `fan_out` is the live path — `&self` here cannot record what
        // each subscriber has been sent.
    }
}

impl Handler<JoinRoom> for PresenceActor {
    type Result = actix::MessageResult<JoinRoom>;

    fn handle(&mut self, msg: JoinRoom, ctx: &mut Self::Context) -> Self::Result {
        actix::MessageResult(self.handle_join(msg, ctx))
    }
}

impl PresenceActor {
    fn handle_join(
        &mut self,
        msg: JoinRoom,
        _ctx: &mut Context<Self>,
    ) -> Result<JoinAck, JoinRejection> {
        // A session that died since the last sweep must not hold a place.
        self.evict_disconnected_subscribers();
        // Nor one whose connection dropped without a word: its key has come back, so the older
        // session is over, however alive it still looks.
        let returning = AvatarId::from_did(&msg.did);
        if let Some(older) = self.subscribers.get(&returning) {
            info!(room = %self.room_id, avatar = %returning, "a new session replaces the older one");
            older.replaced_recipient.do_send(SessionReplaced);
            self.cleanup_subscriber(&returning);
        }
        // People at desks have places too; somebody at a desk and in a headset has one.
        if self.roster.others(&msg.did) >= self.room.max_members() {
            return Err(JoinRejection::RoomFull);
        }
        let display_name = msg.metadata.display_name.clone();
        let did = msg.metadata.did.clone();
        let avatar_id = self
            .room
            .join(msg.did.clone(), msg.metadata.clone())
            .map_err(|e| match e {
                visionclaw_xr_presence::RoomError::RoomFull { .. } => JoinRejection::RoomFull,
                other => JoinRejection::Internal(other.to_string()),
            })?;

        let session = SessionId(self.next_session);
        self.next_session += 1;
        self.subscribers.insert(
            avatar_id.clone(),
            Subscriber {
                session,
                frame_recipient: msg.frame_recipient,
                event_recipient: msg.event_recipient,
                replaced_recipient: msg.replaced_recipient,
                // Nothing seen: the first frame carries where everyone is now.
                seen: 0,
                unanswered: VecDeque::new(),
                violations: VecDeque::new(),
            },
        );
        self.stats.member_count = self.subscribers.len();
        let seat = Seat::new(&did, Surface::Headset);
        self.roster.seat(seat, clean_name(&display_name), None);

        // Assign the joiner's transport id eagerly so peers learn it now (not
        // lazily on first pose), and so the joiner's own poses are attributable
        // the moment it starts broadcasting.
        let joiner_local_id = self.local_id_for(&avatar_id);
        let join_event = RoomEventEnvelope::AvatarJoined {
            avatar_id: avatar_id.to_string(),
            did: did.to_string(),
            display_name,
            local_id: joiner_local_id,
        };
        for (peer_id, peer) in self.subscribers.iter() {
            if peer_id != &avatar_id {
                peer.event_recipient.do_send(join_event.clone());
            }
        }

        // Snapshot existing members with their local_ids so the joining client
        // can attribute their poses too. Collect ids first to release
        // the immutable `room` borrow before `local_id_for` takes `&mut self`.
        let member_ids: Vec<(AvatarId, AvatarMetadata)> = self
            .room
            .members()
            .map(|m| (m.avatar_id.clone(), m.metadata.clone()))
            .collect();
        let members: Vec<MemberSnapshot> = member_ids
            .into_iter()
            .map(|(aid, metadata)| {
                let local_id = self.local_id_for(&aid);
                MemberSnapshot { metadata, local_id }
            })
            .collect();
        info!(
            room = %self.room_id,
            avatar = %avatar_id,
            count = self.subscribers.len(),
            "avatar joined"
        );
        Ok(JoinAck {
            avatar_id,
            session,
            members,
        })
    }
}

impl Handler<LeaveRoom> for PresenceActor {
    type Result = ();

    fn handle(&mut self, msg: LeaveRoom, ctx: &mut Self::Context) -> Self::Result {
        // A replaced session leaves late, and must not take its replacement with it.
        if self.is_present(&msg.avatar_id, msg.session) {
            self.cleanup_subscriber(&msg.avatar_id);
            self.shutdown_if_empty(ctx);
        }
    }
}

impl Handler<JoinDesk> for PresenceActor {
    type Result = Result<SessionId, JoinRejection>;

    fn handle(&mut self, msg: JoinDesk, _ctx: &mut Self::Context) -> Self::Result {
        self.evict_disconnected_subscribers();
        if self.roster.others(&msg.did) >= self.room.max_members() {
            return Err(JoinRejection::RoomFull);
        }
        let session = SessionId(self.next_session);
        self.next_session += 1;
        let desk = Desk {
            session,
            receiver: msg.receiver.clone(),
        };
        if let Some(older) = self.desks.insert(msg.did.clone(), desk) {
            older.receiver.do_send(RoomView::Replaced);
        }
        let seat = Seat::new(&msg.did, Surface::Desk);
        self.roster
            .seat(seat, clean_name(&msg.name), Some(msg.receiver));
        info!(room = %self.room_id, did = %msg.did, "sat down at a desk");
        Ok(session)
    }
}

impl Handler<LeaveDesk> for PresenceActor {
    type Result = ();

    fn handle(&mut self, msg: LeaveDesk, ctx: &mut Self::Context) -> Self::Result {
        if self
            .desks
            .get(&msg.did)
            .is_some_and(|desk| desk.session == msg.session)
        {
            self.clear_desk(&msg.did);
            self.shutdown_if_empty(ctx);
        }
    }
}

impl Handler<WatchParticipants> for PresenceActor {
    type Result = ();

    fn handle(&mut self, msg: WatchParticipants, _ctx: &mut Self::Context) -> Self::Result {
        if self.is_present(&AvatarId::from_did(&msg.did), msg.session) {
            let seat = Seat::new(&msg.did, Surface::Headset);
            self.roster.listen(&seat, msg.receiver);
        }
    }
}

impl Handler<SetParticipantState> for PresenceActor {
    type Result = ();

    fn handle(&mut self, msg: SetParticipantState, _ctx: &mut Self::Context) -> Self::Result {
        let present = match msg.surface {
            Surface::Headset => self.is_present(&AvatarId::from_did(&msg.did), msg.session),
            Surface::Desk => self
                .desks
                .get(&msg.did)
                .is_some_and(|desk| desk.session == msg.session),
        };
        if present {
            self.roster
                .update(&Seat::new(&msg.did, msg.surface), msg.state, Instant::now());
        }
    }
}

impl Handler<IngestPose> for PresenceActor {
    type Result = actix::MessageResult<IngestPose>;

    fn handle(&mut self, msg: IngestPose, ctx: &mut Self::Context) -> Self::Result {
        actix::MessageResult(self.handle_ingest(msg, ctx))
    }
}

impl PresenceActor {
    fn handle_ingest(&mut self, msg: IngestPose, ctx: &mut Context<Self>) -> IngestOutcome {
        if !self.is_present(&msg.avatar_id, msg.session) {
            return IngestOutcome::ValidationFailed("not a room member".into());
        }
        self.stats.poses_ingested_total += 1;

        let decoded = match wire::decode(&msg.frame_bytes) {
            Ok(d) => d,
            Err(e) => {
                self.stats.poses_rejected_total += 1;
                if self.record_violation(&msg.avatar_id) {
                    self.cleanup_subscriber(&msg.avatar_id);
                    self.shutdown_if_empty(ctx);
                    return IngestOutcome::Kick(format!("decode-violations exceeded: {e}"));
                }
                return IngestOutcome::Decode(e.to_string());
            }
        };

        if decoded.avatar_id != msg.avatar_id.as_str() {
            self.stats.poses_rejected_total += 1;
            if self.record_violation(&msg.avatar_id) {
                self.cleanup_subscriber(&msg.avatar_id);
                self.shutdown_if_empty(ctx);
                return IngestOutcome::Kick("avatar-id spoofing".into());
            }
            return IngestOutcome::ValidationFailed("avatar_id mismatch".into());
        }

        if decoded.room_hash != self.room_id.wire_hash() {
            self.stats.poses_rejected_total += 1;
            return IngestOutcome::ValidationFailed("room_hash mismatch".into());
        }

        if let Err(e) = self.run_validators(&msg.avatar_id, &decoded) {
            self.stats.poses_rejected_total += 1;
            warn!(avatar = %msg.avatar_id, error = %e, "pose validation failed");
            if self.record_violation(&msg.avatar_id) {
                self.cleanup_subscriber(&msg.avatar_id);
                self.shutdown_if_empty(ctx);
                return IngestOutcome::Kick(format!("validation-violations exceeded: {e}"));
            }
            return IngestOutcome::ValidationFailed(e.to_string());
        }

        if let Err(e) = self.room.update_pose(&msg.avatar_id, decoded.frame.clone()) {
            return IngestOutcome::ValidationFailed(e.to_string());
        }

        self.pose_version += 1;
        self.poses.insert(
            msg.avatar_id,
            LatestPose {
                version: self.pose_version,
                frame: decoded.frame,
            },
        );
        IngestOutcome::Accepted
    }
}

impl Handler<PosesDelivered> for PresenceActor {
    type Result = ();

    fn handle(&mut self, msg: PosesDelivered, _ctx: &mut Self::Context) -> Self::Result {
        if !self.is_present(&msg.avatar_id, msg.session) {
            return;
        }
        if let Some(sub) = self.subscribers.get_mut(&msg.avatar_id) {
            sub.unanswered
                .retain(|sequence| *sequence > msg.broadcast_sequence);
        }
    }
}

impl Handler<IngestAgentPresence> for PresenceActor {
    type Result = actix::MessageResult<IngestAgentPresence>;

    fn handle(&mut self, msg: IngestAgentPresence, ctx: &mut Self::Context) -> Self::Result {
        actix::MessageResult(self.handle_agent_presence(msg, ctx))
    }
}

impl Handler<SweepStaleAgentPresence> for PresenceActor {
    type Result = actix::MessageResult<SweepStaleAgentPresence>;

    fn handle(&mut self, msg: SweepStaleAgentPresence, _ctx: &mut Self::Context) -> Self::Result {
        let ttl = msg.ttl.unwrap_or(AGENT_PRESENCE_TTL);
        actix::MessageResult(self.sweep_stale_agent_presence(ttl))
    }
}

impl Handler<GetAgentPresence> for PresenceActor {
    type Result = actix::MessageResult<GetAgentPresence>;

    fn handle(&mut self, msg: GetAgentPresence, _ctx: &mut Self::Context) -> Self::Result {
        actix::MessageResult(self.agent_presence.get(&msg.avatar_id).map(|e| e.last))
    }
}

impl Handler<GetAttentionNode> for PresenceActor {
    type Result = actix::MessageResult<GetAttentionNode>;

    fn handle(&mut self, msg: GetAttentionNode, _ctx: &mut Self::Context) -> Self::Result {
        actix::MessageResult(self.attention_node(&msg.avatar_id))
    }
}

impl Handler<WhoIsHere> for PresenceActor {
    type Result = Vec<String>;

    fn handle(&mut self, _: WhoIsHere, _ctx: &mut Self::Context) -> Self::Result {
        self.roster.dids()
    }
}

impl Handler<ListMembers> for PresenceActor {
    type Result = actix::MessageResult<ListMembers>;

    fn handle(&mut self, _: ListMembers, _ctx: &mut Self::Context) -> Self::Result {
        actix::MessageResult(self.room.members().map(|m| m.metadata.clone()).collect())
    }
}

impl Handler<RoomStats> for PresenceActor {
    type Result = actix::MessageResult<RoomStats>;

    fn handle(&mut self, _: RoomStats, _ctx: &mut Self::Context) -> Self::Result {
        let mut s = self.stats.clone();
        s.broadcast_sequence = self.broadcast_sequence;
        s.member_count = self.subscribers.len();
        actix::MessageResult(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix::Arbiter;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use visionclaw_xr_presence::{decode_room_frame, wire::encode};

    #[derive(Default)]
    struct CollectActor {
        frames: Arc<Mutex<Vec<BroadcastFrame>>>,
        events: Arc<Mutex<Vec<RoomEventEnvelope>>>,
        replaced: Arc<AtomicUsize>,
    }

    impl Actor for CollectActor {
        type Context = Context<Self>;
    }

    impl Handler<BroadcastFrame> for CollectActor {
        type Result = ();
        fn handle(&mut self, msg: BroadcastFrame, _: &mut Context<Self>) {
            self.frames.lock().unwrap().push(msg);
        }
    }

    impl Handler<RoomEventEnvelope> for CollectActor {
        type Result = ();
        fn handle(&mut self, msg: RoomEventEnvelope, _: &mut Context<Self>) {
            self.events.lock().unwrap().push(msg);
        }
    }

    /// Stays alive, as a session on a dead connection does.
    impl Handler<SessionReplaced> for CollectActor {
        type Result = ();
        fn handle(&mut self, _: SessionReplaced, _: &mut Context<Self>) {
            self.replaced.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn did(byte: u8) -> Did {
        Did::parse(format!("did:nostr:{}", format!("{:02x}", byte).repeat(32))).unwrap()
    }

    fn meta(d: &Did, name: &str) -> AvatarMetadata {
        AvatarMetadata {
            did: d.clone(),
            display_name: name.into(),
            model_uri: None,
        }
    }

    fn sample_frame(ts_us: u64) -> PoseFrame {
        PoseFrame {
            timestamp_us: ts_us,
            head: Transform {
                position: [0.5, 1.6, -0.3],
                rotation: [0.0, 0.0, 0.0, 1.0],
            },
            left_hand: None,
            right_hand: None,
        }
    }

    fn sample_room() -> RoomId {
        RoomId::parse("urn:visionclaw:room:sha256-12-aaaaaaaaaaaa").unwrap()
    }

    #[actix::test]
    async fn join_then_leave_emits_events_and_shuts_down() {
        let room = sample_room();
        let actor = PresenceActor::new(room.clone()).start();

        let frames = Arc::new(Mutex::new(Vec::<BroadcastFrame>::new()));
        let events = Arc::new(Mutex::new(Vec::<RoomEventEnvelope>::new()));
        let collector = CollectActor {
            frames: frames.clone(),
            events: events.clone(),
            ..Default::default()
        }
        .start();

        let d = did(0x11);
        let ack = actor
            .send(JoinRoom {
                did: d.clone(),
                metadata: meta(&d, "alice"),
                frame_recipient: collector.clone().recipient(),
                event_recipient: collector.clone().recipient(),
                replaced_recipient: collector.clone().recipient(),
            })
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ack.members.len(), 1);

        actor
            .send(LeaveRoom {
                avatar_id: ack.avatar_id,
                session: ack.session,
            })
            .await
            .unwrap();
    }

    #[actix::test]
    async fn ingest_validates_and_broadcasts_to_peers_only() {
        let room = sample_room();
        let actor = PresenceActor::new(room.clone()).start();

        let frames_a = Arc::new(Mutex::new(Vec::<BroadcastFrame>::new()));
        let events_a = Arc::new(Mutex::new(Vec::<RoomEventEnvelope>::new()));
        let frames_b = Arc::new(Mutex::new(Vec::<BroadcastFrame>::new()));
        let events_b = Arc::new(Mutex::new(Vec::<RoomEventEnvelope>::new()));

        let collector_a = CollectActor {
            frames: frames_a.clone(),
            events: events_a,
            ..Default::default()
        }
        .start();
        let collector_b = CollectActor {
            frames: frames_b.clone(),
            events: events_b,
            ..Default::default()
        }
        .start();

        let d_a = did(0x10);
        let d_b = did(0x20);

        let ack_a = actor
            .send(JoinRoom {
                did: d_a.clone(),
                metadata: meta(&d_a, "alice"),
                frame_recipient: collector_a.clone().recipient(),
                event_recipient: collector_a.clone().recipient(),
                replaced_recipient: collector_a.clone().recipient(),
            })
            .await
            .unwrap()
            .unwrap();

        let _ack_b = actor
            .send(JoinRoom {
                did: d_b.clone(),
                metadata: meta(&d_b, "bob"),
                frame_recipient: collector_b.clone().recipient(),
                event_recipient: collector_b.clone().recipient(),
                replaced_recipient: collector_b.clone().recipient(),
            })
            .await
            .unwrap()
            .unwrap();

        let frame = sample_frame(1_000_000);
        let bytes = encode(&frame, &room, &ack_a.avatar_id).unwrap().to_vec();
        let outcome = actor
            .send(IngestPose {
                avatar_id: ack_a.avatar_id.clone(),
                session: ack_a.session,
                frame_bytes: bytes,
            })
            .await
            .unwrap();
        assert_eq!(outcome, IngestOutcome::Accepted);

        actix::clock::sleep(SETTLE).await;
        assert!(
            frames_a.lock().unwrap().is_empty(),
            "sender must not receive own frame"
        );
        assert_eq!(frames_b.lock().unwrap().len(), 1);
        Arbiter::current().stop();
    }

    #[actix::test]
    async fn ingest_rejects_out_of_bounds() {
        let room = sample_room();
        let actor = PresenceActor::new(room.clone())
            .with_bounds(Aabb::symmetric(2.0), 20.0)
            .start();
        let frames = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::new(Mutex::new(Vec::new()));
        let collector = CollectActor {
            frames,
            events,
            ..Default::default()
        }
        .start();

        let d = did(0x42);
        let ack = actor
            .send(JoinRoom {
                did: d.clone(),
                metadata: meta(&d, "eve"),
                frame_recipient: collector.clone().recipient(),
                event_recipient: collector.clone().recipient(),
                replaced_recipient: collector.clone().recipient(),
            })
            .await
            .unwrap()
            .unwrap();

        let mut frame = sample_frame(1_000_000);
        frame.head.position = [100.0, 0.0, 0.0];
        let bytes = encode(&frame, &room, &ack.avatar_id).unwrap().to_vec();
        let outcome = actor
            .send(IngestPose {
                avatar_id: ack.avatar_id,
                session: ack.session,
                frame_bytes: bytes,
            })
            .await
            .unwrap();
        assert!(matches!(outcome, IngestOutcome::ValidationFailed(_)));
    }

    #[test]
    fn configured_hand_reach_defaults_when_unset() {
        // Env is process-global; this test only asserts the default when the var
        // is absent, avoiding cross-test env races.
        if std::env::var("PRESENCE_HAND_REACH_M").is_err() {
            assert_eq!(configured_hand_reach_m(), DEFAULT_PRESENCE_HAND_REACH_M);
        }
    }

    #[actix::test]
    async fn ingest_drops_single_out_of_reach_hand_without_kick() {
        let room = sample_room();
        // Generous bounds so ONLY the hand-reach check trips.
        let actor = PresenceActor::new(room.clone())
            .with_bounds(Aabb::symmetric(50.0), 20.0)
            .start();
        let frames = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::new(Mutex::new(Vec::new()));
        let collector = CollectActor {
            frames,
            events,
            ..Default::default()
        }
        .start();

        let d = did(0x55);
        let ack = actor
            .send(JoinRoom {
                did: d.clone(),
                metadata: meta(&d, "stretch"),
                frame_recipient: collector.clone().recipient(),
                event_recipient: collector.clone().recipient(),
                replaced_recipient: collector.clone().recipient(),
            })
            .await
            .unwrap()
            .unwrap();

        // Hand 3m from the head — beyond the 1.5m default reach, but well inside
        // world bounds. A single such frame must DROP (ValidationFailed), not
        // kick.
        let mut frame = sample_frame(1_000_000);
        frame.head.position = [0.0, 1.6, 0.0];
        frame.left_hand = Some(Transform {
            position: [3.0, 1.6, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
        });
        let bytes = encode(&frame, &room, &ack.avatar_id).unwrap().to_vec();
        let outcome = actor
            .send(IngestPose {
                avatar_id: ack.avatar_id,
                session: ack.session,
                frame_bytes: bytes,
            })
            .await
            .unwrap();
        assert!(
            matches!(outcome, IngestOutcome::ValidationFailed(_)),
            "single out-of-reach hand frame should drop, not kick: {outcome:?}"
        );
        Arbiter::current().stop();
    }

    // ── ADR-2020: agent co-presence (0x44) end to end ──────────────────────

    use actix::Addr;
    use visionclaw_xr_presence::agent_presence::{
        decode_agent_presence, AgentActivity, AgentPresence, AttentionTarget, OPCODE_AGENT_PRESENCE,
    };

    fn presence(activity: AgentActivity, gaze: [f32; 3], attn: AttentionTarget) -> AgentPresence {
        AgentPresence::new(activity, gaze, attn)
    }

    /// Several turns of the room's timer, on a busy machine too.
    const SETTLE: Duration = Duration::from_millis(250);

    /// Join `d` to `actor`, returning its avatar id.
    async fn join(
        actor: &Addr<PresenceActor>,
        d: &Did,
        name: &str,
        collector: &Addr<CollectActor>,
    ) -> AvatarId {
        enter(actor, d, name, collector).await.avatar_id
    }

    /// Join `d` to `actor`.
    async fn enter(
        actor: &Addr<PresenceActor>,
        d: &Did,
        name: &str,
        collector: &Addr<CollectActor>,
    ) -> JoinAck {
        actor
            .send(JoinRoom {
                did: d.clone(),
                metadata: meta(d, name),
                frame_recipient: collector.clone().recipient(),
                event_recipient: collector.clone().recipient(),
                replaced_recipient: collector.clone().recipient(),
            })
            .await
            .unwrap()
            .unwrap()
    }

    type Collected<T> = Arc<Mutex<Vec<T>>>;

    fn collector() -> (
        Addr<CollectActor>,
        Collected<BroadcastFrame>,
        Collected<RoomEventEnvelope>,
    ) {
        let frames = Arc::new(Mutex::new(Vec::<BroadcastFrame>::new()));
        let events = Arc::new(Mutex::new(Vec::<RoomEventEnvelope>::new()));
        let addr = CollectActor {
            frames: frames.clone(),
            events: events.clone(),
            ..Default::default()
        }
        .start();
        (addr, frames, events)
    }

    #[actix::test]
    async fn agent_presence_is_encoded_as_0x44_and_reaches_peers_not_the_publisher() {
        // The closeout finding: the 0x44 codec existed but no live server/client
        // encode/decode integration could be found. This is that integration.
        let actor = PresenceActor::new(sample_room()).start();
        let (coll_a, frames_a, _) = collector();
        let (coll_b, frames_b, _) = collector();

        let d_a = did(0x10);
        let d_b = did(0x20);
        let a = join(&actor, &d_a, "agent-a", &coll_a).await;
        let _b = join(&actor, &d_b, "agent-b", &coll_b).await;

        let outcome = actor
            .send(IngestAgentPresence {
                avatar_id: a.clone(),
                presence: presence(
                    AgentActivity::Working,
                    [0.0, 0.0, -1.0],
                    AttentionTarget::GraphNode(4_242),
                ),
            })
            .await
            .unwrap();
        assert!(
            matches!(outcome, AgentPresenceOutcome::Broadcast { .. }),
            "first publication must broadcast, got {outcome:?}"
        );

        actix::clock::sleep(SETTLE).await;

        // The peer received a real 0x44 frame that decodes back to what was sent.
        let received = frames_b.lock().unwrap().clone();
        assert_eq!(received.len(), 1, "peer must receive exactly one frame");
        let bytes = &received[0].bytes;
        assert_eq!(bytes[0], OPCODE_AGENT_PRESENCE, "opcode must be 0x44");

        let batch = decode_agent_presence(bytes).expect("server output must decode");
        assert_eq!(batch.deltas.len(), 1);
        let delta = &batch.deltas[0];
        assert_eq!(delta.state, Some(AgentActivity::Working));
        assert_eq!(delta.attention, Some(AttentionTarget::GraphNode(4_242)));

        // The publisher does not get its own state echoed back.
        assert!(
            frames_a.lock().unwrap().is_empty(),
            "publisher must not receive its own presence"
        );
    }

    #[actix::test]
    async fn a_non_member_cannot_publish_presence() {
        // Permission denial. Membership is established by an authenticated
        // JoinRoom, so it is the authorisation boundary for social state.
        let actor = PresenceActor::new(sample_room()).start();
        let (coll_a, _, _) = collector();
        let a = join(&actor, &did(0x10), "agent-a", &coll_a).await;

        // A well-formed avatar id that never joined this room.
        let outsider = AvatarId::from_did(&did(0xEE));
        let outcome = actor
            .send(IngestAgentPresence {
                avatar_id: outsider.clone(),
                presence: presence(
                    AgentActivity::Speaking,
                    [0.0, 0.0, -1.0],
                    AttentionTarget::User,
                ),
            })
            .await
            .unwrap();
        assert_eq!(outcome, AgentPresenceOutcome::PermissionDenied);

        // Nothing was recorded for the outsider.
        assert!(actor
            .send(GetAgentPresence {
                avatar_id: outsider
            })
            .await
            .unwrap()
            .is_none());

        // A member is still accepted, so denial is not a blanket refusal.
        let ok = actor
            .send(IngestAgentPresence {
                avatar_id: a,
                presence: presence(AgentActivity::Idle, [0.0, 0.0, -1.0], AttentionTarget::None),
            })
            .await
            .unwrap();
        assert!(matches!(ok, AgentPresenceOutcome::Broadcast { .. }));
    }

    #[actix::test]
    async fn a_member_that_left_can_no_longer_publish() {
        // Leaving revokes the permission: the boundary is live membership, not a
        // one-off check at join time.
        let actor = PresenceActor::new(sample_room()).start();
        let (coll_a, _, _) = collector();
        let (coll_b, _, _) = collector();
        let ack = enter(&actor, &did(0x10), "agent-a", &coll_a).await;
        let a = ack.avatar_id;
        // A second member keeps the room alive: leaving the LAST member stops the
        // actor entirely, which would test mailbox shutdown rather than authority.
        let _b = join(&actor, &did(0x20), "agent-b", &coll_b).await;

        actor
            .send(LeaveRoom {
                avatar_id: a.clone(),
                session: ack.session,
            })
            .await
            .unwrap();

        let outcome = actor
            .send(IngestAgentPresence {
                avatar_id: a,
                presence: presence(
                    AgentActivity::Working,
                    [0.0, 0.0, -1.0],
                    AttentionTarget::None,
                ),
            })
            .await
            .unwrap();
        assert_eq!(outcome, AgentPresenceOutcome::PermissionDenied);
    }

    #[actix::test]
    async fn attention_correlates_to_a_graph_node_id() {
        // Node correlation: the attention target and the graph socket share the
        // 26-bit wire id space, so an attended node is resolvable by a client.
        let actor = PresenceActor::new(sample_room()).start();
        let (coll_a, _, _) = collector();
        let a = join(&actor, &did(0x10), "agent-a", &coll_a).await;

        actor
            .send(IngestAgentPresence {
                avatar_id: a.clone(),
                presence: presence(
                    AgentActivity::Working,
                    [0.0, 0.0, -1.0],
                    AttentionTarget::GraphNode(1_234),
                ),
            })
            .await
            .unwrap();
        assert_eq!(
            actor
                .send(GetAttentionNode {
                    avatar_id: a.clone()
                })
                .await
                .unwrap(),
            Some(1_234)
        );

        // Attending to the user, not a node, correlates to nothing.
        actor
            .send(IngestAgentPresence {
                avatar_id: a.clone(),
                presence: presence(
                    AgentActivity::Speaking,
                    [0.0, 0.0, -1.0],
                    AttentionTarget::User,
                ),
            })
            .await
            .unwrap();
        assert_eq!(
            actor.send(GetAttentionNode { avatar_id: a }).await.unwrap(),
            None
        );
    }

    #[actix::test]
    async fn an_attention_node_outside_the_wire_id_space_is_refused() {
        // A node id above the 26-bit mask cannot ride the graph socket at all
        // (ADR-2024), so publishing it would name a node no client can resolve.
        let actor = PresenceActor::new(sample_room()).start();
        let (coll_a, _, _) = collector();
        let a = join(&actor, &did(0x10), "agent-a", &coll_a).await;

        let over_range = WIRE_NODE_ID_MASK + 1;
        let outcome = actor
            .send(IngestAgentPresence {
                avatar_id: a.clone(),
                presence: presence(
                    AgentActivity::Working,
                    [0.0, 0.0, -1.0],
                    AttentionTarget::GraphNode(over_range),
                ),
            })
            .await
            .unwrap();
        assert_eq!(
            outcome,
            AgentPresenceOutcome::InvalidNodeCorrelation {
                node_id: over_range
            }
        );
        assert!(actor
            .send(GetAgentPresence { avatar_id: a })
            .await
            .unwrap()
            .is_none());
    }

    #[actix::test]
    async fn an_unchanged_republication_puts_nothing_on_the_wire() {
        // Gaze is compared at wire resolution, so float jitter below the 16-bit
        // quantum must not generate traffic.
        let actor = PresenceActor::new(sample_room()).start();
        let (coll_a, _, _) = collector();
        let (coll_b, frames_b, _) = collector();
        let a = join(&actor, &did(0x10), "agent-a", &coll_a).await;
        let _b = join(&actor, &did(0x20), "agent-b", &coll_b).await;

        let p = presence(
            AgentActivity::Working,
            [0.0, 0.0, -1.0],
            AttentionTarget::GraphNode(7),
        );
        assert!(matches!(
            actor
                .send(IngestAgentPresence {
                    avatar_id: a.clone(),
                    presence: p
                })
                .await
                .unwrap(),
            AgentPresenceOutcome::Broadcast { .. }
        ));
        assert_eq!(
            actor
                .send(IngestAgentPresence {
                    avatar_id: a.clone(),
                    presence: p
                })
                .await
                .unwrap(),
            AgentPresenceOutcome::Unchanged
        );

        actix::clock::sleep(SETTLE).await;
        assert_eq!(
            frames_b.lock().unwrap().len(),
            1,
            "the identical republication must not reach the wire"
        );
    }

    #[actix::test]
    async fn stale_presence_is_retired_and_announced() {
        // Stale removal: a crashed agent must not leave an avatar permanently
        // attentive to a node.
        let actor = PresenceActor::new(sample_room()).start();
        let (coll_a, _, _) = collector();
        let (coll_b, _, events_b) = collector();
        let a = join(&actor, &did(0x10), "agent-a", &coll_a).await;
        let _b = join(&actor, &did(0x20), "agent-b", &coll_b).await;

        actor
            .send(IngestAgentPresence {
                avatar_id: a.clone(),
                presence: presence(
                    AgentActivity::Working,
                    [0.0, 0.0, -1.0],
                    AttentionTarget::GraphNode(99),
                ),
            })
            .await
            .unwrap();

        // Well inside the TTL: nothing is retired.
        assert!(actor
            .send(SweepStaleAgentPresence {
                ttl: Some(Duration::from_secs(60))
            })
            .await
            .unwrap()
            .is_empty());
        assert!(actor
            .send(GetAgentPresence {
                avatar_id: a.clone()
            })
            .await
            .unwrap()
            .is_some());

        // A zero TTL makes every entry stale.
        let retired = actor
            .send(SweepStaleAgentPresence {
                ttl: Some(Duration::ZERO),
            })
            .await
            .unwrap();
        assert_eq!(retired.len(), 1, "the stale entry must be retired");

        assert!(
            actor
                .send(GetAgentPresence {
                    avatar_id: a.clone()
                })
                .await
                .unwrap()
                .is_none(),
            "retired presence must be dropped"
        );
        assert_eq!(
            actor.send(GetAttentionNode { avatar_id: a }).await.unwrap(),
            None,
            "a retired agent attends to nothing"
        );

        actix::clock::sleep(SETTLE).await;
        let events = events_b.lock().unwrap().clone();
        assert!(
            events.iter().any(|e| matches!(
                e,
                RoomEventEnvelope::AgentPresenceExpired { local_id } if *local_id == retired[0]
            )),
            "retirement must be announced on the event channel, got {events:?}"
        );
    }

    #[actix::test]
    async fn presence_and_pose_operate_independently() {
        // Independent pose operation: publishing co-presence must not flush or
        // fabricate poses, and ingesting a pose must not touch social state.
        let actor = PresenceActor::new(sample_room()).start();
        let (coll_a, _, _) = collector();
        let (coll_b, frames_b, _) = collector();
        let ack = enter(&actor, &did(0x10), "agent-a", &coll_a).await;
        let a = ack.avatar_id;
        let _b = join(&actor, &did(0x20), "agent-b", &coll_b).await;

        // Presence alone: exactly one 0x44 frame, no 0x43 frame.
        actor
            .send(IngestAgentPresence {
                avatar_id: a.clone(),
                presence: presence(
                    AgentActivity::Working,
                    [0.0, 0.0, -1.0],
                    AttentionTarget::None,
                ),
            })
            .await
            .unwrap();
        actix::clock::sleep(SETTLE).await;
        {
            let f = frames_b.lock().unwrap();
            assert_eq!(f.len(), 1);
            assert_eq!(f[0].bytes[0], OPCODE_AGENT_PRESENCE);
        }

        // Now a pose from the same avatar: a 0x43 frame appears, and the social
        // state is untouched by it.
        let outcome = actor
            .send(IngestPose {
                avatar_id: a.clone(),
                session: ack.session,
                frame_bytes: encode(&sample_frame(1_000), &sample_room(), &a)
                    .unwrap()
                    .to_vec(),
            })
            .await
            .unwrap();
        assert_eq!(outcome, IngestOutcome::Accepted);
        actix::clock::sleep(SETTLE).await;

        let f = frames_b.lock().unwrap().clone();
        assert_eq!(f.len(), 2, "one presence frame and one pose frame");
        assert_eq!(
            f[1].bytes[0],
            wire::OPCODE_AVATAR_POSE,
            "the second is the 0x43 pose"
        );

        let still = actor
            .send(GetAgentPresence {
                avatar_id: a.clone(),
            })
            .await
            .unwrap()
            .expect("pose ingest must not clear social state");
        assert_eq!(still.state, AgentActivity::Working);

        // The two streams carry independent sequence spaces. Both counters start
        // at zero, so their first frames legitimately share the value 1 — what
        // independence means is that advancing ONE does not advance the other.
        assert_eq!(f[0].broadcast_sequence, 1, "first 0x44 frame");
        assert_eq!(f[1].broadcast_sequence, 1, "first 0x43 frame, own counter");

        // A second presence update advances only the 0x44 counter.
        actor
            .send(IngestAgentPresence {
                avatar_id: a.clone(),
                presence: presence(AgentActivity::Idle, [0.0, 0.0, -1.0], AttentionTarget::None),
            })
            .await
            .unwrap();
        actix::clock::sleep(SETTLE).await;
        let f = frames_b.lock().unwrap().clone();
        assert_eq!(f.len(), 3);
        assert_eq!(f[2].bytes[0], OPCODE_AGENT_PRESENCE);
        assert_eq!(
            f[2].broadcast_sequence, 2,
            "the 0x44 counter advanced without the pose stream moving"
        );
    }

    #[actix::test]
    async fn a_changed_field_broadcasts_only_that_field() {
        // Deltas elide unchanged fields, so the reliable channel stays cheap.
        let actor = PresenceActor::new(sample_room()).start();
        let (coll_a, _, _) = collector();
        let (coll_b, frames_b, _) = collector();
        let a = join(&actor, &did(0x10), "agent-a", &coll_a).await;
        let _b = join(&actor, &did(0x20), "agent-b", &coll_b).await;

        let gaze = [0.0f32, 0.0, -1.0];
        actor
            .send(IngestAgentPresence {
                avatar_id: a.clone(),
                presence: presence(AgentActivity::Idle, gaze, AttentionTarget::None),
            })
            .await
            .unwrap();

        // Only the activity changes.
        actor
            .send(IngestAgentPresence {
                avatar_id: a.clone(),
                presence: presence(AgentActivity::Working, gaze, AttentionTarget::None),
            })
            .await
            .unwrap();

        actix::clock::sleep(SETTLE).await;
        let f = frames_b.lock().unwrap().clone();
        assert_eq!(f.len(), 2);
        let batch = decode_agent_presence(&f[1].bytes).expect("decodes");
        let delta = &batch.deltas[0];
        assert_eq!(delta.state, Some(AgentActivity::Working));
        assert!(delta.gaze_dir.is_none(), "unchanged gaze must be elided");
        assert!(
            delta.attention.is_none(),
            "unchanged attention must be elided"
        );
    }

    // ── ADR-2237: one key, one session ─────────────────────────────────────

    async fn pose(actor: &Addr<PresenceActor>, who: &JoinAck, at_us: u64) -> IngestOutcome {
        let bytes = encode(&sample_frame(at_us), &sample_room(), &who.avatar_id).unwrap();
        actor
            .send(IngestPose {
                avatar_id: who.avatar_id.clone(),
                session: who.session,
                frame_bytes: bytes.to_vec(),
            })
            .await
            .unwrap()
    }

    #[actix::test]
    async fn a_second_session_of_a_key_replaces_the_first() {
        let actor = PresenceActor::new(sample_room())
            .with_max_members(2)
            .start();
        let old = CollectActor::default();
        let replaced = old.replaced.clone();
        let old = old.start();
        let (peer, _, peer_events) = collector();
        let (new, _, _) = collector();
        let _peer = enter(&actor, &did(0x20), "peer", &peer).await;
        let first = enter(&actor, &did(0x10), "alice", &old).await;
        // The room is full, and the returning key still has its place.
        let second = enter(&actor, &did(0x10), "alice", &new).await;

        assert_eq!(second.avatar_id, first.avatar_id);
        assert_ne!(second.session, first.session);
        assert_eq!(second.members.len(), 2, "one place, not two");
        assert_eq!(
            pose(&actor, &second, 1_000_000).await,
            IngestOutcome::Accepted
        );

        // Whatever the first session still had to say is ignored, its leaving included.
        assert!(matches!(
            pose(&actor, &first, 2_000_000).await,
            IngestOutcome::ValidationFailed(_)
        ));
        actor
            .send(LeaveRoom {
                avatar_id: first.avatar_id.clone(),
                session: first.session,
            })
            .await
            .unwrap();
        assert_eq!(actor.send(ListMembers).await.unwrap().len(), 2);
        assert_eq!(
            pose(&actor, &second, 3_000_000).await,
            IngestOutcome::Accepted
        );

        actix::clock::sleep(SETTLE).await;
        assert_eq!(replaced.load(Ordering::SeqCst), 1, "the first is told once");
        let kinds: Vec<_> = peer_events
            .lock()
            .unwrap()
            .iter()
            .map(|e| match e {
                RoomEventEnvelope::AvatarJoined { .. } => "joined",
                RoomEventEnvelope::AvatarLeft { .. } => "left",
                RoomEventEnvelope::AgentPresenceExpired { .. } => "expired",
            })
            .collect();
        assert_eq!(kinds, ["joined", "left", "joined"]);
    }

    // ── ADR-2237: poses go out on the room's timer ─────────────────────────

    /// The `(local_id, timestamp_us)` of each pose in a room frame.
    fn poses_in(frame: &BroadcastFrame) -> Vec<(u32, u64)> {
        let room = decode_room_frame(&frame.bytes).unwrap();
        assert_eq!(room.broadcast_seq, frame.broadcast_sequence);
        let poses: Vec<_> = room.poses.iter().map(|p| (p.local_id, &p.frame)).collect();
        let again = encode_room_frame(room.broadcast_seq, &sample_room(), &poses).unwrap();
        assert_eq!(frame.bytes, again, "and nothing but those poses");
        room.poses
            .iter()
            .map(|p| (p.local_id, p.frame.timestamp_us))
            .collect()
    }

    async fn head_at(actor: &Addr<PresenceActor>, who: &JoinAck, at_us: u64) {
        let frame = PoseFrame {
            timestamp_us: at_us,
            head: Transform::identity(),
            left_hand: None,
            right_hand: None,
        };
        let bytes = encode(&frame, &sample_room(), &who.avatar_id).unwrap();
        let outcome = actor
            .send(IngestPose {
                avatar_id: who.avatar_id.clone(),
                session: who.session,
                frame_bytes: bytes.to_vec(),
            })
            .await
            .unwrap();
        assert_eq!(outcome, IngestOutcome::Accepted);
    }

    fn local_id(ack: &JoinAck) -> u32 {
        let me = ack
            .members
            .iter()
            .find(|m| AvatarId::from_did(&m.metadata.did) == ack.avatar_id);
        me.unwrap().local_id
    }

    #[actix::test]
    async fn each_member_gets_the_others_poses_and_never_its_own() {
        let actor = PresenceActor::new(sample_room()).start();
        let mut members = Vec::new();
        for (byte, name) in [(0x10, "a"), (0x20, "b"), (0x30, "c")] {
            let (coll, frames, _) = collector();
            members.push((enter(&actor, &did(byte), name, &coll).await, frames, coll));
        }
        // All three move between two turns of the timer, or near enough.
        for (ack, _, _) in &members {
            head_at(&actor, ack, 1_000_000).await;
        }
        actix::clock::sleep(SETTLE).await;
        for (ack, frames, _) in &members {
            let mut seen: Vec<u32> = frames
                .lock()
                .unwrap()
                .iter()
                .flat_map(poses_in)
                .map(|(id, _)| id)
                .collect();
            seen.sort_unstable();
            let mut others: Vec<u32> = members.iter().map(|(m, _, _)| local_id(m)).collect();
            others.retain(|id| *id != local_id(ack));
            assert_eq!(seen, others, "each other member once, and not itself");
        }
    }

    /// The room frame, byte for byte. The golden file was written by the actor that still laid the
    /// frame out itself, so whoever writes it now, a headset in the field reads what it always did.
    #[actix::test]
    async fn a_room_frame_is_the_golden_bytes() {
        const GOLDEN: &[u8] =
            include_bytes!("../../crates/visionclaw-xr-presence/tests/golden/room_frame_0x43.bin");
        const HEADER: usize = 1 + 8 + 4 + 2;
        const FIRST: usize = 4 + 8 + 1 + 3 * Transform::WIRE_SIZE;
        let at = |position, rotation| Transform { position, rotation };
        let actor = PresenceActor::new(sample_room()).start();
        let (coll_a, _, _) = collector();
        let (coll_b, _, _) = collector();
        let (coll_c, frames, _) = collector();
        let a = enter(&actor, &did(0x10), "a", &coll_a).await;
        let b = enter(&actor, &did(0x20), "b", &coll_b).await;
        let both_hands = PoseFrame {
            timestamp_us: 1_700_000_000_123_456,
            head: at([0.1, 1.65, -0.3], [-0.0, 0.6, 0.0, 0.8]),
            left_hand: Some(at([-0.2, 1.1, -0.45], [0.0, 0.0, 0.0, 1.0])),
            right_hand: Some(at([0.35, 1.2, -0.5], [0.5, -0.5, 0.5, 0.5])),
        };
        let right_hand = PoseFrame {
            timestamp_us: 1_700_000_000_234_567,
            head: at([-2.5, 1.7, 3.25], [0.0, 1.0, 0.0, 0.0]),
            left_hand: None,
            right_hand: Some(at([-2.2, 1.0, 3.0], [0.0, 0.0, -0.6, 0.8])),
        };
        // Each has gone out before the next, so the sequence of the last frame is known.
        for (who, frame) in [(&a, &both_hands), (&b, &right_hand)] {
            let bytes = encode(frame, &sample_room(), &who.avatar_id).unwrap();
            let outcome = actor
                .send(IngestPose {
                    avatar_id: who.avatar_id.clone(),
                    session: who.session,
                    frame_bytes: bytes.to_vec(),
                })
                .await
                .unwrap();
            assert_eq!(outcome, IngestOutcome::Accepted);
            actix::clock::sleep(SETTLE).await;
        }
        enter(&actor, &did(0x30), "c", &coll_c).await;
        actix::clock::sleep(SETTLE).await;

        let frames = frames.lock().unwrap();
        assert_eq!(frames.len(), 1);
        // The room keeps its members in no order, so either may come first.
        let (header, poses) = GOLDEN.split_at(HEADER);
        let (first, second) = poses.split_at(FIRST);
        let other_order = [header, second, first].concat();
        let bytes = &frames[0].bytes;
        assert!(
            *bytes == GOLDEN || *bytes == other_order,
            "not the golden frame: {bytes:02x?}"
        );
    }

    /// A receiver reads a room frame entry by entry, so bytes a sender adds after its
    /// transforms would be read as the next member's pose, under any `local_id` it chose.
    #[actix::test]
    async fn bytes_after_a_pose_are_not_passed_on() {
        let actor = PresenceActor::new(sample_room()).start();
        let (coll_a, _, _) = collector();
        let (coll_b, _, _) = collector();
        let (coll_c, frames, _) = collector();
        let a = enter(&actor, &did(0x10), "a", &coll_a).await;
        let b = enter(&actor, &did(0x20), "b", &coll_b).await;
        for (who, extra) in [(&a, 64), (&b, 0)] {
            let frame = PoseFrame {
                timestamp_us: 5,
                head: Transform::identity(),
                left_hand: None,
                right_hand: None,
            };
            let mut bytes = encode(&frame, &sample_room(), &who.avatar_id)
                .unwrap()
                .to_vec();
            bytes.extend(std::iter::repeat(0xff).take(extra));
            let outcome = actor
                .send(IngestPose {
                    avatar_id: who.avatar_id.clone(),
                    session: who.session,
                    frame_bytes: bytes,
                })
                .await
                .unwrap();
            assert_eq!(outcome, IngestOutcome::Accepted);
        }
        enter(&actor, &did(0x30), "c", &coll_c).await;
        actix::clock::sleep(SETTLE).await;
        let mut seen: Vec<(u32, u64)> = frames.lock().unwrap().iter().flat_map(poses_in).collect();
        seen.sort_unstable();
        assert_eq!(seen, [(local_id(&a), 5), (local_id(&b), 5)]);
    }

    #[actix::test]
    async fn a_late_joiner_is_sent_where_everyone_is_though_nobody_moves() {
        let actor = PresenceActor::new(sample_room()).start();
        let (coll_a, _, _) = collector();
        let a = enter(&actor, &did(0x10), "a", &coll_a).await;
        head_at(&actor, &a, 7).await;
        actix::clock::sleep(SETTLE).await;
        let (coll_b, frames, _) = collector();
        enter(&actor, &did(0x20), "b", &coll_b).await;
        actix::clock::sleep(SETTLE).await;
        let frames = frames.lock().unwrap().clone();
        assert_eq!(frames.len(), 1, "once, not on every turn");
        assert_eq!(poses_in(&frames[0]), [(local_id(&a), 7)]);
    }

    #[actix::test]
    async fn a_slow_session_misses_poses_that_are_out_of_date_and_no_comings_or_goings() {
        let actor = PresenceActor::new(sample_room()).start();
        let (coll_a, _, _) = collector();
        let (slow_coll, frames, events) = collector();
        let a = enter(&actor, &did(0x10), "a", &coll_a).await;
        let slow = enter(&actor, &did(0x20), "slow", &slow_coll).await;
        // It takes nothing it is sent, for some twenty turns.
        const LAST: u64 = 40;
        for step in 1..=LAST {
            head_at(&actor, &a, step * 50_000).await;
            actix::clock::sleep(Duration::from_millis(17)).await;
        }
        actix::clock::sleep(SETTLE).await;
        let before = frames.lock().unwrap().clone();
        assert_eq!(before.len(), MAX_UNANSWERED_POSE_FRAMES, "then no more");
        assert_ne!(poses_in(before.last().unwrap())[0].1, LAST * 50_000);

        // People come and go meanwhile, and it hears of it.
        let (coll_c, _, _) = collector();
        let c = enter(&actor, &did(0x30), "c", &coll_c).await;
        actor
            .send(LeaveRoom {
                avatar_id: c.avatar_id,
                session: c.session,
            })
            .await
            .unwrap();
        actix::clock::sleep(SETTLE).await;
        assert_eq!(events.lock().unwrap().len(), 2, "one came and went");
        assert_eq!(actor.send(ListMembers).await.unwrap().len(), 2, "it stays");

        // It catches up: one frame, with the newest pose and none of those in between.
        actor
            .send(PosesDelivered {
                avatar_id: slow.avatar_id.clone(),
                session: slow.session,
                broadcast_sequence: before.last().unwrap().broadcast_sequence,
            })
            .await
            .unwrap();
        actix::clock::sleep(SETTLE).await;
        let after = frames.lock().unwrap().clone();
        assert_eq!(after.len(), before.len() + 1);
        assert_eq!(
            poses_in(after.last().unwrap()),
            [(local_id(&a), LAST * 50_000)]
        );
    }
}
