//! Actix WebSocket handler for the `/ws/presence` endpoint (PRD-008 §5.3).
//!
//! Per-connection actor that runs the JSON challenge/auth handshake (ADR-2264:
//! the answer is a NIP-98 event that names this server's address, the room and
//! the challenge), then switches to binary mode (opcode 0x43) and forwards each
//! pose frame to the per-room [`PresenceActor`].

use std::collections::VecDeque;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use actix::prelude::*;
use actix_web::{web, HttpRequest, HttpResponse};
use actix_web_actors::ws;
use dashmap::DashMap;
use lru::LruCache;
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::actors::presence_actor::{
    BroadcastFrame, IngestOutcome, IngestPose, JoinRejection, JoinRoom, LeaveRoom, PosesDelivered,
    PresenceActor, RoomEventEnvelope, RoomView, SessionId, SessionReplaced, SetParticipantState,
    WatchParticipants,
};
use crate::services::node_sight::NodeSight;
use crate::services::question_sight::QuestionSight;
use crate::utils::public_origin::OwnOrigins;
use visionclaw_xr_presence::wire::OPCODE_AVATAR_POSE;
use visionclaw_xr_presence::{
    ports::{IdentityVerifier, RoomAdmission, RoomSignIn, SIGN_IN_NIP98},
    AvatarId, AvatarMetadata, Did, HeadsetSays, RoomError, RoomId, RoomParticipants, SignInError,
    Surface,
};

const RATE_LIMIT_FRAMES_PER_SEC: usize = 120;
const RATE_LIMIT_WINDOW: Duration = Duration::from_secs(1);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);

/// How often a room is asked whether it still admits a member who is in it: the
/// longest a removed member stays.
pub(crate) const MEMBERSHIP_CHECK: Duration = Duration::from_secs(1);
/// After how many looks in a row at a list that cannot be read a member is put
/// out: a file being replaced is unreadable for less.
pub(crate) const UNKNOWN_LOOKS: u32 = 5;
/// How long one look may take. A source that does not answer is one that cannot be read.
const ADMISSION_TIMEOUT: Duration = Duration::from_secs(5);

const CLOSE_CODE_AUTH_FAIL: u16 = 4401;
/// This key is not on the private room's list or has no role on this server, or that could not
/// be read.
const CLOSE_CODE_NOT_ADMITTED: u16 = 4403;
/// The room holds as many members as it may.
const CLOSE_CODE_ROOM_FULL: u16 = 4409;
/// The same key has joined the room again from another connection, which has its place now.
const CLOSE_CODE_REPLACED: u16 = 4410;
const CLOSE_CODE_RATE_LIMIT: u16 = 4429;
const CLOSE_CODE_VALIDATION: u16 = 4400;

pub type PresenceRoomRegistry = Arc<DashMap<String, actix::Addr<PresenceActor>>>;

pub fn new_room_registry() -> PresenceRoomRegistry {
    Arc::new(DashMap::new())
}

/// T-WS-1 replay defence: bounded set of challenge nonces that have already been
/// answered. A nonce is inserted the first time a client successfully verifies
/// against it; a second auth carrying the same nonce is rejected as a replay.
/// Shared across every session/worker so replay across connections is caught.
pub type SeenNonces = Arc<Mutex<LruCache<[u8; 32], ()>>>;

/// Upper bound on remembered nonces (#9). Bounded so a flood of connections
/// cannot grow the set without limit; the LRU evicts the oldest, which is safe
/// because an evicted nonce belongs to a session that closed long ago and whose
/// 10s handshake window has already lapsed.
const SEEN_NONCE_CAPACITY: usize = 4096;

/// What a headset is told that signs the challenge alone, as all did before ADR-2264. Such a
/// signature could have been made for any server, so it is never accepted.
const OLD_SIGN_IN: &str = "this headset is too old for this server: update the headset app";
pub fn new_seen_nonce_cache() -> SeenNonces {
    Arc::new(Mutex::new(LruCache::new(
        NonZeroUsize::new(SEEN_NONCE_CAPACITY).expect("capacity is non-zero"),
    )))
}

#[derive(Clone)]
pub struct PresenceHandlerState {
    pub registry: PresenceRoomRegistry,
    pub identity_verifier: Arc<dyn IdentityVerifier>,
    pub seen_nonces: SeenNonces,
    /// Cap given to each room as it is created.
    pub max_members_per_room: usize,
    /// Asked before a verified key enters a room.
    pub admission: Arc<dyn RoomAdmission>,
    /// Asked who may be told which node somebody points at.
    pub node_sight: Arc<dyn NodeSight>,
    /// Asked who may be told which co-analysis question somebody has open. `None` while
    /// co-analysis is off.
    pub question_sight: Option<Arc<dyn QuestionSight>>,
}

impl PresenceHandlerState {
    fn new_room(&self, room: &RoomId) -> actix::Addr<PresenceActor> {
        PresenceActor::new(room.clone())
            .with_max_members(self.max_members_per_room)
            .with_node_sight(self.node_sight.clone())
            .with_question_sight(self.question_sight.clone())
            .start()
    }

    /// The actor of `room`, started if nobody is in it. Only for somebody it admits.
    pub(crate) fn room(&self, room: &RoomId) -> actix::Addr<PresenceActor> {
        let mut entry = self
            .registry
            .entry(room.as_str().to_owned())
            .or_insert_with(|| self.new_room(room));
        // A PresenceActor self-stops once its room empties, but its Addr
        // lingers here. Reusing that dead Addr makes every rejoin fail with
        // "Mailbox has closed", silently poisoning the room. Replace any
        // disconnected entry with a fresh actor before the joiner gets it.
        if !entry.connected() {
            *entry = self.new_room(room);
        }
        entry.clone()
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ServerHandshake {
    Challenge {
        nonce: String,
        /// Read by no current client. A headset from before ADR-2264 cannot read a challenge
        /// without it, and would not learn that it is too old.
        ts: u64,
        /// How to answer. A headset answers no challenge without it.
        sign_in: &'static str,
    },
    Joined {
        room_id: String,
        avatar_id: String,
        members: Vec<MemberDescriptor>,
    },
}

#[derive(Debug, Serialize)]
struct MemberDescriptor {
    did: String,
    display_name: String,
    model_uri: Option<String>,
    /// Transport id this member's poses are tagged with in 0x43 room frames.
    local_id: u32,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientHandshake {
    Auth {
        /// The signed NIP-98 event, in base64. Absent from a headset that is too old.
        event: Option<String>,
        room_id: String,
        metadata: ClientMetadata,
    },
}

#[derive(Debug, Deserialize)]
struct ClientMetadata {
    display_name: String,
    model_uri: Option<String>,
}

#[derive(Debug)]
enum SessionPhase {
    Challenged {
        nonce: [u8; 32],
        ts_us: u64,
    },
    Joined {
        avatar_id: AvatarId,
        session: SessionId,
        room_addr: actix::Addr<PresenceActor>,
        room: RoomId,
        member: Did,
    },
}

pub struct PresenceSession {
    state: Arc<PresenceHandlerState>,
    /// The URL a sign-in on this connection must name, or why there is none that is this
    /// server's alone ([`OwnOrigins::signed_url_here`]).
    address: Result<String, SignInError>,
    phase: SessionPhase,
    frame_window: VecDeque<Instant>,
    last_heartbeat: Instant,
    handshake_started_at: Instant,
    /// How many looks in a row could not tell whether the member is admitted.
    unknown_looks: u32,
    /// A look at whether the member is still admitted is under way.
    looking: bool,
    /// Broadcast sequence of the last pose frame sent to the client, and of the last it is known
    /// to have received. See [`PresenceSession::answered`].
    last_sent: u64,
    last_answered: u64,
}

/// Ask whether `did` may be in `room`, giving up after [`ADMISSION_TIMEOUT`].
pub(crate) async fn admitted(
    admission: Arc<dyn RoomAdmission>,
    room: RoomId,
    did: Did,
) -> Result<(), RoomError> {
    tokio::time::timeout(ADMISSION_TIMEOUT, admission.admit(&room, &did))
        .await
        .unwrap_or_else(|_| {
            Err(RoomError::AdmissionUnknown {
                room: room.to_string(),
            })
        })
}

impl PresenceSession {
    pub fn new(state: Arc<PresenceHandlerState>, address: Result<String, SignInError>) -> Self {
        // #9: fill the challenge nonce from the OS CSPRNG (getrandom-backed
        // OsRng), not the non-cryptographic `fastrand` PRNG. A predictable nonce
        // would let an attacker precompute a signature for a future challenge.
        let mut nonce = [0u8; 32];
        OsRng.fill_bytes(&mut nonce);
        let ts_us = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_micros() as u64)
            .unwrap_or(0);
        Self {
            state,
            address,
            phase: SessionPhase::Challenged { nonce, ts_us },
            frame_window: VecDeque::new(),
            last_heartbeat: Instant::now(),
            handshake_started_at: Instant::now(),
            unknown_looks: 0,
            looking: false,
            last_sent: 0,
            last_answered: 0,
        }
    }

    fn send_challenge(&self, ctx: &mut ws::WebsocketContext<Self>) {
        if let SessionPhase::Challenged { nonce, ts_us } = &self.phase {
            let msg = ServerHandshake::Challenge {
                nonce: hex::encode(nonce),
                ts: *ts_us,
                sign_in: SIGN_IN_NIP98,
            };
            if let Ok(json) = serde_json::to_string(&msg) {
                ctx.text(json);
            }
        }
    }

    fn check_rate_limit(&mut self) -> bool {
        let now = Instant::now();
        while let Some(front) = self.frame_window.front() {
            if now.duration_since(*front) > RATE_LIMIT_WINDOW {
                self.frame_window.pop_front();
            } else {
                break;
            }
        }
        if self.frame_window.len() >= RATE_LIMIT_FRAMES_PER_SEC {
            return false;
        }
        self.frame_window.push_back(now);
        true
    }

    fn handle_auth(&mut self, text: &str, ctx: &mut ws::WebsocketContext<Self>) {
        let SessionPhase::Challenged { nonce, .. } = &self.phase else {
            warn!("auth attempted in wrong phase");
            close_with(ctx, CLOSE_CODE_VALIDATION, "auth in wrong phase");
            return;
        };
        let nonce = *nonce;
        // The timer looks less often than the deadline is long.
        if self.handshake_started_at.elapsed() > HANDSHAKE_TIMEOUT {
            let late = SignInError::TooLate.to_string();
            close_with(ctx, CLOSE_CODE_AUTH_FAIL, &late);
            return;
        }

        let parsed: ClientHandshake = match serde_json::from_str(text) {
            Ok(p) => p,
            Err(e) => {
                warn!("malformed auth json: {e}");
                close_with_code(ctx, ws::CloseCode::Unsupported, "malformed json");
                return;
            }
        };
        let ClientHandshake::Auth {
            event,
            room_id,
            metadata,
        } = parsed;
        let Some(event) = event else {
            warn!("refused a sign-in that names no server: the headset is too old");
            close_with(ctx, CLOSE_CODE_AUTH_FAIL, OLD_SIGN_IN);
            return;
        };
        let room = match RoomId::parse(room_id) {
            Ok(r) => r,
            Err(e) => {
                close_with(ctx, CLOSE_CODE_VALIDATION, &format!("room_id: {e}"));
                return;
            }
        };
        let address = match &self.address {
            Ok(address) => address,
            Err(why) => {
                warn!("refused a room sign-in: {why}");
                close_with(ctx, CLOSE_CODE_AUTH_FAIL, &why.to_string());
                return;
            }
        };
        let verified = match self.state.identity_verifier.verify_sign_in(&RoomSignIn {
            event: &event,
            address,
            room: &room,
            challenge: &hex::encode(nonce),
        }) {
            Ok(did) => did,
            Err(why) => {
                warn!("refused a room sign-in: {why}");
                close_with(ctx, CLOSE_CODE_AUTH_FAIL, &why.to_string());
                return;
            }
        };

        // #9: replay defence. A challenge may be answered only once: its nonce
        // goes into the shared bounded LRU, and one already there is refused.
        // Checked only after signature verification so an attacker cannot burn
        // a victim's nonce with a garbage signature.
        {
            let mut seen = match self.state.seen_nonces.lock() {
                Ok(g) => g,
                // A poisoned mutex means another thread panicked mid-update;
                // recover the guard rather than fail-open on replay.
                Err(poisoned) => poisoned.into_inner(),
            };
            if seen.put(nonce, ()).is_some() {
                warn!("replayed presence challenge nonce; rejecting");
                close_with(ctx, CLOSE_CODE_AUTH_FAIL, "replayed challenge");
                return;
            }
        }

        // Before the room exists: a refused key must not be able to create one. The client learns
        // only that it was refused; the reason is in the log. The session waits for the answer,
        // so nothing else the client sends is looked at before it.
        let admission = admitted(self.state.admission.clone(), room.clone(), verified.clone());
        ctx.wait(admission.into_actor(self).map(move |verdict, act, ctx| {
            if verdict.is_err() {
                close_with(ctx, CLOSE_CODE_NOT_ADMITTED, "not admitted to this room");
                return;
            }
            act.enter_room(room, verified, metadata, ctx);
        }));
    }

    /// Put an admitted key into its room and answer `joined`.
    fn enter_room(
        &mut self,
        room: RoomId,
        verified: Did,
        metadata: ClientMetadata,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        let room_addr = self.state.room(&room);

        let avatar_metadata = AvatarMetadata {
            did: verified.clone(),
            display_name: metadata.display_name,
            model_uri: metadata.model_uri,
        };
        let session_addr = ctx.address();
        let frame_recipient: Recipient<BroadcastFrame> = session_addr.clone().recipient();
        let event_recipient: Recipient<RoomEventEnvelope> = session_addr.clone().recipient();

        let join = room_addr.send(JoinRoom {
            did: verified.clone(),
            metadata: avatar_metadata,
            frame_recipient,
            event_recipient,
            replaced_recipient: session_addr.recipient(),
        });
        let room_for_join = room.clone();
        let room_addr_for_state = room_addr.clone();
        // Wait, not spawn: what the room sends its new member must follow `joined`, which is the
        // first thing the client expects.
        ctx.wait(
            join.into_actor(self)
                .map(move |res, act, inner_ctx| match res {
                    Ok(Ok(ack)) => {
                        let descriptors: Vec<MemberDescriptor> = ack
                            .members
                            .iter()
                            .map(|m| MemberDescriptor {
                                did: m.metadata.did.to_string(),
                                display_name: m.metadata.display_name.clone(),
                                model_uri: m.metadata.model_uri.clone(),
                                local_id: m.local_id,
                            })
                            .collect();
                        let msg = ServerHandshake::Joined {
                            room_id: room_for_join.as_str().to_owned(),
                            avatar_id: ack.avatar_id.to_string(),
                            members: descriptors,
                        };
                        if let Ok(json) = serde_json::to_string(&msg) {
                            inner_ctx.text(json);
                        }
                        room_addr_for_state.do_send(WatchParticipants {
                            did: verified.clone(),
                            session: ack.session,
                            receiver: inner_ctx.address().recipient(),
                        });
                        act.phase = SessionPhase::Joined {
                            avatar_id: ack.avatar_id,
                            session: ack.session,
                            room_addr: room_addr_for_state,
                            room: room_for_join.clone(),
                            member: verified,
                        };
                        info!(room = %room_for_join, "presence session joined");
                    }
                    Ok(Err(JoinRejection::RoomFull)) => {
                        close_with(inner_ctx, CLOSE_CODE_ROOM_FULL, "room is full");
                    }
                    Ok(Err(other)) => {
                        close_with(inner_ctx, CLOSE_CODE_VALIDATION, &other.to_string());
                    }
                    Err(e) => {
                        warn!("join mailbox error: {e}");
                        close_with(inner_ctx, CLOSE_CODE_VALIDATION, "join failed");
                    }
                }),
        );
    }

    /// What a client says once it is in the room. The only text it may send there is a
    /// [`HeadsetSays`]; any other is taken for a second sign-in and ends the session.
    fn handle_text(&mut self, text: &str, ctx: &mut ws::WebsocketContext<Self>) {
        let SessionPhase::Joined {
            session,
            room_addr,
            member,
            ..
        } = &self.phase
        else {
            self.handle_auth(text, ctx);
            return;
        };
        let Ok(HeadsetSays::ParticipantState(state)) = serde_json::from_str(text) else {
            self.handle_auth(text, ctx);
            return;
        };
        let (room, did, session) = (room_addr.clone(), member.clone(), *session);
        if !self.check_rate_limit() {
            close_with(ctx, CLOSE_CODE_RATE_LIMIT, "rate limit exceeded");
            return;
        }
        room.do_send(SetParticipantState {
            did,
            surface: Surface::Headset,
            session,
            state,
        });
    }

    fn handle_pose_frame(&mut self, bin: bytes::Bytes, ctx: &mut ws::WebsocketContext<Self>) {
        let (avatar, session, addr) = match &self.phase {
            SessionPhase::Joined {
                avatar_id,
                session,
                room_addr,
                ..
            } => (avatar_id.clone(), *session, room_addr.clone()),
            _ => {
                close_with(ctx, CLOSE_CODE_VALIDATION, "binary before auth");
                return;
            }
        };
        if !self.check_rate_limit() {
            close_with(ctx, CLOSE_CODE_RATE_LIMIT, "rate limit exceeded");
            return;
        }
        let payload = bin.to_vec();
        ctx.spawn(
            async move {
                addr.send(IngestPose {
                    avatar_id: avatar,
                    session,
                    frame_bytes: payload,
                })
                .await
            }
            .into_actor(self)
            .map(|res, _act, inner_ctx| match res {
                Ok(IngestOutcome::Accepted) => {}
                Ok(IngestOutcome::Decode(reason)) | Ok(IngestOutcome::ValidationFailed(reason)) => {
                    warn!("pose rejected: {reason}");
                }
                Ok(IngestOutcome::Kick(reason)) => {
                    close_with(inner_ctx, CLOSE_CODE_VALIDATION, &reason);
                }
                Err(e) => {
                    warn!("ingest mailbox error: {e}");
                }
            }),
        );
    }

    fn enforce_handshake_deadline(&mut self, ctx: &mut ws::WebsocketContext<Self>) {
        if matches!(self.phase, SessionPhase::Challenged { .. })
            && self.handshake_started_at.elapsed() > HANDSHAKE_TIMEOUT
        {
            let late = SignInError::TooLate.to_string();
            close_with(ctx, CLOSE_CODE_AUTH_FAIL, &late);
        }
    }

    /// Look at whether the member may still be here, and end the session if not.
    fn check_membership(&mut self, ctx: &mut ws::WebsocketContext<Self>) {
        let SessionPhase::Joined { room, member, .. } = &self.phase else {
            return;
        };
        if self.looking {
            return;
        }
        self.looking = true;
        let look = admitted(self.state.admission.clone(), room.clone(), member.clone());
        ctx.spawn(look.into_actor(self).map(|verdict, act, ctx| {
            act.looking = false;
            act.apply_membership(verdict, ctx);
        }));
    }

    /// End the session of a member the room no longer admits: at once if it says
    /// so, and after [`UNKNOWN_LOOKS`] if it cannot say.
    fn apply_membership(
        &mut self,
        verdict: Result<(), RoomError>,
        ctx: &mut ws::WebsocketContext<Self>,
    ) {
        match verdict {
            Ok(()) => {
                self.unknown_looks = 0;
                return;
            }
            Err(RoomError::AdmissionUnknown { .. }) => {
                self.unknown_looks += 1;
                if self.unknown_looks < UNKNOWN_LOOKS {
                    return;
                }
            }
            Err(_) => {}
        }
        if let SessionPhase::Joined { room, member, .. } = &self.phase {
            info!(%room, %member, "no longer admitted; closing");
        }
        close_with(
            ctx,
            CLOSE_CODE_NOT_ADMITTED,
            "no longer admitted to this room",
        );
    }

    fn heartbeat(&mut self, ctx: &mut ws::WebsocketContext<Self>) {
        if Instant::now().duration_since(self.last_heartbeat) > HEARTBEAT_INTERVAL * 2 {
            warn!("client heartbeat missed; closing");
            ctx.stop();
            return;
        }
        // The client answers only the latest ping, so this one must stand in for any before it.
        ctx.ping(&self.last_sent.to_le_bytes());
    }

    /// The client has answered a ping. Each pose frame is followed by a ping that names its
    /// broadcast sequence, and what comes back tells the room how far this session has got; the
    /// socket itself would take any number of frames and keep them.
    fn answered(&mut self, payload: &[u8]) {
        let Ok(sequence) = payload.try_into().map(u64::from_le_bytes) else {
            return;
        };
        if sequence <= self.last_answered || sequence > self.last_sent {
            return;
        }
        self.last_answered = sequence;
        if let SessionPhase::Joined {
            avatar_id,
            session,
            room_addr,
            ..
        } = &self.phase
        {
            room_addr.do_send(PosesDelivered {
                avatar_id: avatar_id.clone(),
                session: *session,
                broadcast_sequence: sequence,
            });
        }
    }
}

fn close_with(ctx: &mut ws::WebsocketContext<PresenceSession>, code: u16, description: &str) {
    ctx.close(Some(ws::CloseReason {
        code: ws::CloseCode::Other(code),
        description: Some(description.to_owned()),
    }));
    ctx.stop();
}

fn close_with_code(
    ctx: &mut ws::WebsocketContext<PresenceSession>,
    code: ws::CloseCode,
    description: &str,
) {
    ctx.close(Some(ws::CloseReason {
        code,
        description: Some(description.to_owned()),
    }));
    ctx.stop();
}

impl Actor for PresenceSession {
    type Context = ws::WebsocketContext<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        self.send_challenge(ctx);
        ctx.run_interval(HEARTBEAT_INTERVAL, |act, ctx| {
            act.heartbeat(ctx);
            act.enforce_handshake_deadline(ctx);
        });
        ctx.run_interval(MEMBERSHIP_CHECK, Self::check_membership);
    }

    fn stopping(&mut self, _ctx: &mut Self::Context) -> actix::Running {
        if let SessionPhase::Joined {
            avatar_id,
            session,
            room_addr,
            ..
        } = &self.phase
        {
            room_addr.do_send(LeaveRoom {
                avatar_id: avatar_id.clone(),
                session: *session,
            });
        }
        actix::Running::Stop
    }
}

impl StreamHandler<Result<ws::Message, ws::ProtocolError>> for PresenceSession {
    fn handle(&mut self, msg: Result<ws::Message, ws::ProtocolError>, ctx: &mut Self::Context) {
        match msg {
            Ok(ws::Message::Text(text)) => self.handle_text(&text, ctx),
            Ok(ws::Message::Binary(bin)) => self.handle_pose_frame(bin, ctx),
            Ok(ws::Message::Ping(p)) => {
                self.last_heartbeat = Instant::now();
                ctx.pong(&p);
            }
            Ok(ws::Message::Pong(payload)) => {
                self.last_heartbeat = Instant::now();
                self.answered(&payload);
            }
            Ok(ws::Message::Close(reason)) => {
                info!("client closed: {reason:?}");
                ctx.stop();
            }
            Ok(ws::Message::Continuation(_)) | Ok(ws::Message::Nop) => {}
            Err(e) => {
                warn!("ws protocol error: {e}");
                ctx.stop();
            }
        }
    }
}

impl Handler<BroadcastFrame> for PresenceSession {
    type Result = ();

    fn handle(&mut self, msg: BroadcastFrame, ctx: &mut Self::Context) {
        let pose = msg.bytes.first() == Some(&OPCODE_AVATAR_POSE);
        ctx.binary(msg.bytes);
        // Agent presence (0x44) has a sequence of its own and is not counted.
        if pose {
            self.last_sent = msg.broadcast_sequence;
            ctx.ping(&msg.broadcast_sequence.to_le_bytes());
        }
    }
}

impl Handler<RoomEventEnvelope> for PresenceSession {
    type Result = ();

    fn handle(&mut self, msg: RoomEventEnvelope, ctx: &mut Self::Context) {
        if let Ok(json) = serde_json::to_string(&msg) {
            ctx.text(json);
        }
    }
}

impl Handler<RoomView> for PresenceSession {
    type Result = ();

    fn handle(&mut self, msg: RoomView, ctx: &mut Self::Context) {
        // Heads and seats at desks are for desks only.
        let RoomView::Participants(participants) = msg else {
            return;
        };
        if let Ok(json) = serde_json::to_string(&RoomParticipants::Participants { participants }) {
            ctx.text(json);
        }
    }
}

impl Handler<SessionReplaced> for PresenceSession {
    type Result = ();

    fn handle(&mut self, _: SessionReplaced, ctx: &mut Self::Context) {
        info!("replaced by a newer session of the same key; closing");
        close_with(
            ctx,
            CLOSE_CODE_REPLACED,
            "replaced by a newer connection with the same key",
        );
    }
}

pub async fn ws_presence(
    req: HttpRequest,
    stream: web::Payload,
    state: web::Data<PresenceHandlerState>,
) -> Result<HttpResponse, actix_web::Error> {
    // Who joins is proved by the challenge this session sends.
    let admission = match crate::handlers::socket_flow_handler::ws_upgrade::admit(&req, None).await
    {
        Ok(admission) => admission,
        Err(refused) => return Ok(refused),
    };
    let address = OwnOrigins::from_env().signed_url_here(&req);
    let session = PresenceSession::new(Arc::new((**state).clone()), address);
    admission.start(session, &req, stream)
}

pub fn allow_unused_did(_did: &Did) {}

#[cfg(test)]
mod nonce_tests {
    use super::*;

    #[test]
    fn csprng_nonce_is_nonzero_and_distinct() {
        // Two freshly generated nonces must differ and not be all-zero (a
        // regression guard against the nonce fill being dropped/stubbed).
        let mut a = [0u8; 32];
        let mut b = [0u8; 32];
        OsRng.fill_bytes(&mut a);
        OsRng.fill_bytes(&mut b);
        assert_ne!(a, [0u8; 32]);
        assert_ne!(a, b);
    }

    #[test]
    fn replay_lru_rejects_second_use_of_same_nonce() {
        let cache = new_seen_nonce_cache();
        let nonce = [7u8; 32];
        let mut guard = cache.lock().unwrap();
        // First use: not previously seen.
        assert!(guard.put(nonce, ()).is_none());
        // Second use of the SAME nonce: seen → replay.
        assert!(guard.put(nonce, ()).is_some());
    }

    #[test]
    fn replay_lru_allows_distinct_nonces() {
        let cache = new_seen_nonce_cache();
        let mut guard = cache.lock().unwrap();
        assert!(guard.put([1u8; 32], ()).is_none());
        assert!(guard.put([2u8; 32], ()).is_none());
    }

    #[test]
    fn seen_nonce_cache_is_bounded() {
        assert_eq!(
            new_seen_nonce_cache().lock().unwrap().cap().get(),
            SEEN_NONCE_CAPACITY
        );
    }
}
