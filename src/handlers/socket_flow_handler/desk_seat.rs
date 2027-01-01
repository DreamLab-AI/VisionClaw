//! A place in a presence room for somebody at a desk (ADR-2260), over the `/wss` socket their
//! browser already has open.
//!
//! The key is the one that socket was signed in with, so taking a seat asks for no signature, and
//! nothing a frame says about identity is read. Whether the room admits that key is decided by the
//! same [`RoomAdmission`](visionclaw_xr_presence::ports::RoomAdmission) as for a headset, asked
//! before the seat is taken and every second after. Until then nothing about the room is sent,
//! and a refusal says nothing about it either.
//!
//! Client to server, each with its fields under `data`:
//!
//! - `roomJoin {room, name?}`: only ever sent because its user asked to join.
//! - `roomState {selected?, held?, candidate?}`: what they point at, and the co-analysis question
//!   they show the room, if any (ADR-2282, point 7). Ignored without a seat.
//! - `roomLeave`
//!
//! Server to client, also with their fields under `data`:
//!
//! - `roomJoined {room}`, `roomRefused {reason}` (`not_admitted`, `room_full`, `bad_room`,
//!   `too_soon`, `unavailable`), `roomLeft {reason}` (`left`, `not_admitted`, `replaced`,
//!   `signed_out`, `unavailable`)
//! - `roomParticipants {participants}`: everybody else in the room, and never before `roomJoined`. A
//!   `candidate` is in it only for those who may see that question.
//! - `roomHeads {heads}`: where headset users' heads are.

use std::time::{Duration, Instant};

use actix::prelude::*;
use actix_web::web;
use serde_json::{json, Value};
use tracing::info;
use visionclaw_xr_presence::{Did, ParticipantState, RoomError, RoomId, Surface};

use crate::actors::messages::SendToClientText;
use crate::actors::presence_actor::{
    JoinDesk, JoinRejection, LeaveDesk, PresenceActor, RoomView, SessionId, SetParticipantState,
};
use crate::handlers::presence_handler::{
    admitted, PresenceHandlerState, MEMBERSHIP_CHECK, UNKNOWN_LOOKS,
};

/// Each attempt to join asks the role store, so one socket may not make them back to back.
const JOIN_SPACING: Duration = Duration::from_millis(250);
/// A room tells of changes five times a second, so passing on more than this from one desk would
/// only fill its mailbox.
const STATE_SPACING: Duration = Duration::from_millis(100);

/// When the newest thing a desk has said may go to its room. Whatever arrives while one is
/// waiting replaces it, so the last word always gets there.
#[derive(Default)]
struct Pace {
    last: Option<Instant>,
    waiting: bool,
}

impl Pace {
    /// How long to wait before passing on, or `None` if a wait is already running.
    fn offer(&mut self, now: Instant) -> Option<Duration> {
        if self.waiting {
            return None;
        }
        self.waiting = true;
        Some(self.last.map_or(Duration::ZERO, |last| {
            STATE_SPACING.saturating_sub(now.saturating_duration_since(last))
        }))
    }

    fn passed(&mut self, now: Instant) {
        self.waiting = false;
        self.last = Some(now);
    }
}

type Rooms = web::Data<PresenceHandlerState>;

/// One `/wss` socket's link to the presence rooms.
#[derive(Default)]
pub struct DeskLink {
    rooms: Option<Rooms>,
    /// The key this socket has proved. A development sign-in only asserts one, and has none.
    member: Option<Did>,
    seat: Option<Addr<DeskSeat>>,
    last_join: Option<Instant>,
}

impl DeskLink {
    pub fn new(rooms: Option<Rooms>) -> Self {
        Self {
            rooms,
            ..Default::default()
        }
    }

    /// The socket acts for this key from now on, or for nobody. A seat belongs to the key that
    /// took it.
    pub fn signed_in_as(&mut self, pubkey: Option<&str>) {
        let member = pubkey.and_then(|key| Did::parse(format!("did:nostr:{key}")).ok());
        if member != self.member {
            self.vacate("signed_out");
            self.member = member;
        }
    }

    /// Handle a frame. `false` if it is not one of the room's.
    pub fn handle(
        &mut self,
        kind: &str,
        frame: &Value,
        socket: Recipient<SendToClientText>,
    ) -> bool {
        let data = frame.get("data").unwrap_or(&Value::Null);
        match kind {
            "roomJoin" => {
                if let Err(reason) = self.join(data, &socket) {
                    // Their browser now shows them out and says nothing more, so a seat
                    // left behind would go on showing what they last pointed at.
                    self.vacate("left");
                    say(&socket, "roomRefused", json!({ "reason": reason }));
                }
            }
            "roomState" => {
                if let (Some(seat), Ok(state)) = (
                    &self.seat,
                    serde_json::from_value::<ParticipantState>(data.clone()),
                ) {
                    seat.do_send(PointAt(state));
                }
            }
            "roomLeave" => self.vacate("left"),
            _ => return false,
        }
        true
    }

    fn join(
        &mut self,
        data: &Value,
        socket: &Recipient<SendToClientText>,
    ) -> Result<(), &'static str> {
        let (Some(rooms), Some(member)) = (&self.rooms, &self.member) else {
            return Err("not_admitted");
        };
        let field = |name| data.get(name).and_then(Value::as_str).unwrap_or_default();
        let room = RoomId::parse(field("room")).map_err(|_| "bad_room")?;
        if self.last_join.is_some_and(|at| at.elapsed() < JOIN_SPACING) {
            return Err("too_soon");
        }
        self.last_join = Some(Instant::now());
        let seat = DeskSeat {
            rooms: rooms.clone(),
            room,
            member: member.clone(),
            name: field("name").to_owned(),
            socket: socket.clone(),
            place: None,
            unknown_looks: 0,
            looking: false,
            said: ParticipantState::default(),
            pace: Pace::default(),
        };
        self.vacate("left");
        self.seat = Some(seat.start());
        Ok(())
    }

    /// Give up the seat, if there is one: the socket has closed, or its user has left.
    pub fn vacate(&mut self, reason: &'static str) {
        if let Some(seat) = self.seat.take() {
            seat.do_send(Vacate(reason));
        }
    }
}

#[derive(Message)]
#[rtype(result = "()")]
struct PointAt(ParticipantState);

#[derive(Message)]
#[rtype(result = "()")]
struct Vacate(&'static str);

fn say(socket: &Recipient<SendToClientText>, kind: &str, data: Value) {
    socket.do_send(SendToClientText(
        json!({ "type": kind, "data": data }).to_string(),
    ));
}

/// One stay of one person at one desk, from the question whether they may enter to their leaving.
struct DeskSeat {
    rooms: Rooms,
    room: RoomId,
    member: Did,
    name: String,
    socket: Recipient<SendToClientText>,
    /// Set once the room has taken them in.
    place: Option<(Addr<PresenceActor>, SessionId)>,
    unknown_looks: u32,
    looking: bool,
    /// The newest thing this desk has said, and when it may be passed on.
    said: ParticipantState,
    pace: Pace,
}

impl DeskSeat {
    fn pass_on(&mut self, _: &mut Context<Self>) {
        self.pace.passed(Instant::now());
        if let Some((room, session)) = &self.place {
            room.do_send(SetParticipantState {
                did: self.member.clone(),
                surface: Surface::Desk,
                session: *session,
                state: self.said.clone(),
            });
        }
    }

    fn refuse(&self, reason: &str, ctx: &mut Context<Self>) {
        say(&self.socket, "roomRefused", json!({ "reason": reason }));
        ctx.stop();
    }

    fn leave(&mut self, reason: &str, ctx: &mut Context<Self>) {
        if let Some((room, session)) = self.place.take() {
            room.do_send(LeaveDesk {
                did: self.member.clone(),
                session,
            });
        }
        say(&self.socket, "roomLeft", json!({ "reason": reason }));
        ctx.stop();
    }

    fn enter(&mut self, ctx: &mut Context<Self>) {
        let room = self.rooms.room(&self.room);
        let join = room.send(JoinDesk {
            did: self.member.clone(),
            name: self.name.clone(),
            receiver: ctx.address().recipient(),
        });
        // Wait, not spawn, as for a headset: the room's first list can be here before its answer is
        // read, and must follow `roomJoined`. Only this seat waits, not the socket and not the room.
        ctx.wait(
            join.into_actor(self)
                .map(move |answer, act, ctx| match answer {
                    Ok(Ok(session)) => {
                        act.place = Some((room, session));
                        say(
                            &act.socket,
                            "roomJoined",
                            json!({ "room": act.room.as_str() }),
                        );
                        ctx.run_interval(MEMBERSHIP_CHECK, Self::check);
                    }
                    Ok(Err(JoinRejection::RoomFull)) => act.refuse("room_full", ctx),
                    Ok(Err(JoinRejection::Internal(_))) | Err(_) => act.refuse("unavailable", ctx),
                }),
        );
    }

    /// Ask again whether they may be here. A socket that has gone without a word ends the seat.
    fn check(&mut self, ctx: &mut Context<Self>) {
        if !self.socket.connected() {
            self.leave("left", ctx);
            return;
        }
        if self
            .place
            .as_ref()
            .is_some_and(|(room, _)| !room.connected())
        {
            self.leave("unavailable", ctx);
            return;
        }
        if self.looking {
            return;
        }
        self.looking = true;
        let look = admitted(
            self.rooms.admission.clone(),
            self.room.clone(),
            self.member.clone(),
        );
        ctx.spawn(look.into_actor(self).map(|verdict, act, ctx| {
            act.looking = false;
            match verdict {
                Ok(()) => act.unknown_looks = 0,
                Err(RoomError::AdmissionUnknown { .. })
                    if act.unknown_looks + 1 < UNKNOWN_LOOKS =>
                {
                    act.unknown_looks += 1;
                }
                Err(_) => {
                    info!(room = %act.room, member = %act.member, "no longer admitted; leaving");
                    act.leave("not_admitted", ctx);
                }
            }
        }));
    }
}

impl Actor for DeskSeat {
    type Context = Context<Self>;

    fn started(&mut self, ctx: &mut Self::Context) {
        let look = admitted(
            self.rooms.admission.clone(),
            self.room.clone(),
            self.member.clone(),
        );
        ctx.spawn(
            look.into_actor(self)
                .map(|verdict, act, ctx| match verdict {
                    Ok(()) => act.enter(ctx),
                    Err(_) => act.refuse("not_admitted", ctx),
                }),
        );
    }
}

impl Handler<PointAt> for DeskSeat {
    type Result = ();

    fn handle(&mut self, msg: PointAt, ctx: &mut Self::Context) {
        if self.place.is_none() {
            return;
        }
        self.said = msg.0;
        match self.pace.offer(Instant::now()) {
            None => {}
            Some(Duration::ZERO) => self.pass_on(ctx),
            Some(wait) => {
                ctx.run_later(wait, Self::pass_on);
            }
        }
    }
}

impl Handler<Vacate> for DeskSeat {
    type Result = ();

    fn handle(&mut self, msg: Vacate, ctx: &mut Self::Context) {
        self.leave(msg.0, ctx);
    }
}

impl Handler<RoomView> for DeskSeat {
    type Result = ();

    fn handle(&mut self, msg: RoomView, ctx: &mut Self::Context) {
        match msg {
            RoomView::Participants(participants) => say(
                &self.socket,
                "roomParticipants",
                json!({ "participants": participants }),
            ),
            RoomView::Heads(heads) => say(&self.socket, "roomHeads", json!({ "heads": heads })),
            RoomView::Replaced => {
                // The room has already given the place to the newer one.
                self.place = None;
                self.leave("replaced", ctx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flood_of_states_reaches_the_room_at_most_once_in_a_spacing() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut pace = Pace::default();
        assert_eq!(pace.offer(at(0)), Some(Duration::ZERO));
        pace.passed(at(0));
        assert_eq!(pace.offer(at(10)), Some(Duration::from_millis(90)));
        // The rest of the flood rides on the wait already running.
        assert!((11..100).all(|ms| pace.offer(at(ms)).is_none()));
        pace.passed(at(100));
        assert_eq!(pace.offer(at(500)), Some(Duration::ZERO));
    }
}
