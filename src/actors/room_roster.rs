//! What each person in a presence room is told about the others (ADR-2260): who is there, at a
//! desk or in a headset, and which node they hold or have selected.
//!
//! Every receiver has a list of their own. A node is named in it only if the graph's visibility
//! rule shows that node both to the receiver and to the person pointing at it; otherwise it is
//! left out, exactly as if nothing were selected. A list is sent only when it differs from the
//! last one that receiver got, so a selection somebody may not see does not show up as traffic
//! either.
//!
//! A co-analysis question that somebody shows the room (ADR-2282, point 7) goes the same way: its
//! identifier is in the list only if both of them may see the question. Nothing else about it is
//! known here, and nothing is ever said of a verdict. Everybody who is told of one fetches it, and
//! every new one is looked up, so a seat can show one only every [`SHOWN_SPACING`].

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::time::{Duration, Instant};

use actix::{Message, Recipient};
use visionclaw_xr_presence::{Did, HeadPosition, Participant, ParticipantState, Surface};

use crate::services::node_sight::Sight;
use crate::services::question_sight::{QuestionAccess, QuestionLook};

/// How long after a seat has shown a question it can show the next. A person who reads what they show
/// takes longer. In between it shows none, and what it last asked for is shown when the time is up:
/// nobody is told that it was held back, and the seat's own person sees no other sign of it than that
/// others hear of it up to this much later. Taking a question back is never held up.
pub(super) const SHOWN_SPACING: Duration = Duration::from_secs(2);

/// What a room tells somebody in it, for their session to put on the wire.
#[derive(Message, Debug, Clone, PartialEq)]
#[rtype(result = "()")]
pub enum RoomView {
    /// Everybody else in the room; replaces the last list.
    Participants(Vec<Participant>),
    /// Where headset users' heads are; replaces the last list. Only desks are sent it: a headset
    /// draws the others from their poses.
    Heads(Vec<HeadPosition>),
    /// The same key has sat down at another desk, and this one is no longer in the room.
    Replaced,
}

/// One person may be at a desk and in a headset at once.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Seat {
    did: String,
    headset: bool,
}

impl Seat {
    pub(super) fn new(did: &Did, surface: Surface) -> Self {
        Self {
            did: did.to_string(),
            headset: surface == Surface::Headset,
        }
    }

    fn pubkey(&self) -> &str {
        self.did.strip_prefix("did:nostr:").unwrap_or(&self.did)
    }

    /// As a [`QuestionLook`] has it.
    fn key(&self) -> String {
        self.pubkey().to_ascii_lowercase()
    }
}

struct Occupant {
    name: String,
    /// What the others may be told of. Its question is there only if its turn has come.
    state: ParticipantState,
    /// The question that this seat wants to show.
    wants: Option<String>,
    receiver: Option<Recipient<RoomView>>,
    /// The receiver is known to understand these lists. One that is not gets a single list, by
    /// which it can tell that the room does.
    understands: bool,
    sent: Option<Vec<Participant>>,
    sent_heads: Vec<HeadPosition>,
}

/// What has changed for the receiver at a seat: the people, and where the heads are.
type News = (Seat, Option<Vec<Participant>>, Option<Vec<HeadPosition>>);

#[derive(Default)]
pub(super) struct Roster {
    seats: BTreeMap<Seat, Occupant>,
    /// When each seat last began to show a question. Leaving and coming back does not change it.
    began: BTreeMap<Seat, Instant>,
}

impl Roster {
    /// Seat somebody. A headset is given its receiver later, with [`Self::listen`].
    pub(super) fn seat(&mut self, seat: Seat, name: String, receiver: Option<Recipient<RoomView>>) {
        let understands = !seat.headset;
        self.seats.insert(
            seat,
            Occupant {
                name,
                state: ParticipantState::default(),
                wants: None,
                receiver,
                understands,
                sent: None,
                sent_heads: Vec::new(),
            },
        );
    }

    pub(super) fn listen(&mut self, seat: &Seat, receiver: Recipient<RoomView>) {
        if let Some(occupant) = self.seats.get_mut(seat) {
            occupant.receiver = Some(receiver);
        }
    }

    pub(super) fn leave(&mut self, seat: &Seat) {
        self.seats.remove(seat);
    }

    /// Take what somebody says of themselves. Saying it shows that they know these lists.
    pub(super) fn update(&mut self, seat: &Seat, state: ParticipantState, now: Instant) {
        if let Some(occupant) = self.seats.get_mut(seat) {
            occupant.understands = true;
            let mut state = state.checked();
            occupant.wants = state.candidate.take();
            // The same one goes on being shown; any other has to wait for its turn.
            let shown = occupant.state.candidate.take();
            state.candidate = shown.filter(|shown| occupant.wants.as_ref() == Some(shown));
            occupant.state = state;
            if !seat.headset {
                occupant.state.head = None;
            }
        }
        self.show_what_is_due(now);
    }

    /// Show every question whose turn has come.
    pub(super) fn show_what_is_due(&mut self, now: Instant) {
        self.began
            .retain(|_, began| now.duration_since(*began) < SHOWN_SPACING);
        for (seat, occupant) in &mut self.seats {
            if occupant.wants != occupant.state.candidate && !self.began.contains_key(seat) {
                occupant.state.candidate.clone_from(&occupant.wants);
                self.began.insert(seat.clone(), now);
            }
        }
    }

    /// Every node somebody here points at.
    pub(super) fn nodes(&self) -> HashSet<u32> {
        self.seats.values().flat_map(|o| o.state.nodes()).collect()
    }

    /// The questions people here show the room, and everybody who might be told of them. `None` if
    /// there is no such question.
    pub(super) fn questions(&self) -> Option<QuestionLook> {
        let shown = self.seats.iter().filter_map(|(seat, occupant)| {
            let question = occupant.state.candidate.clone()?;
            Some((seat.key(), question))
        });
        let shown: BTreeSet<_> = shown.collect();
        (!shown.is_empty()).then(|| QuestionLook {
            shown,
            keys: self.seats.keys().map(Seat::key).collect(),
        })
    }

    /// Everybody here, once for each seat.
    pub(super) fn dids(&self) -> Vec<String> {
        self.seats.keys().map(|seat| seat.did.clone()).collect()
    }

    /// How many people are here besides `did`, however many seats each has.
    pub(super) fn others(&self, did: &Did) -> usize {
        self.seats
            .keys()
            .map(|seat| seat.did.as_str())
            .filter(|other| *other != did.as_str())
            .collect::<HashSet<_>>()
            .len()
    }

    /// Send every receiver what has changed for them, going by `sight` and `access`.
    pub(super) fn publish(&mut self, sight: &Sight, access: &QuestionAccess) {
        let mut out: Vec<News> = Vec::new();
        for (seat, occupant) in &self.seats {
            if occupant.receiver.is_none() || (!occupant.understands && occupant.sent.is_some()) {
                continue;
            }
            let list = self.list_for(seat, sight, access);
            let list = (occupant.sent.as_ref() != Some(&list)).then_some(list);
            let heads = if seat.headset {
                None
            } else {
                Some(self.heads_for(seat)).filter(|heads| *heads != occupant.sent_heads)
            };
            if list.is_some() || heads.is_some() {
                out.push((seat.clone(), list, heads));
            }
        }
        for (seat, list, heads) in out {
            let Some(occupant) = self.seats.get_mut(&seat) else {
                continue;
            };
            let Some(receiver) = &occupant.receiver else {
                continue;
            };
            // What a full mailbox refuses is not marked as sent, so the next round tries again
            // with whatever is true by then.
            if let Some(list) = list {
                if receiver
                    .try_send(RoomView::Participants(list.clone()))
                    .is_ok()
                {
                    occupant.sent = Some(list);
                }
            }
            if let Some(heads) = heads {
                if receiver.try_send(RoomView::Heads(heads.clone())).is_ok() {
                    occupant.sent_heads = heads;
                }
            }
        }
    }

    fn list_for(
        &self,
        receiver: &Seat,
        sight: &Sight,
        access: &QuestionAccess,
    ) -> Vec<Participant> {
        let receiver_key = receiver.key();
        let shown = |node: &u32, holder: &Seat| {
            sight.get(node).is_some_and(|node| {
                node.is_visible_to(Some(receiver.pubkey()))
                    && node.is_visible_to(Some(holder.pubkey()))
            })
        };
        self.seats
            .iter()
            .filter(|(seat, _)| *seat != receiver)
            .map(|(seat, occupant)| Participant {
                did: seat.did.clone(),
                name: occupant.name.clone(),
                surface: if seat.headset {
                    Surface::Headset
                } else {
                    Surface::Desk
                },
                selected: occupant.state.selected.filter(|node| shown(node, seat)),
                held: occupant
                    .state
                    .held
                    .iter()
                    .copied()
                    .filter(|node| shown(node, seat))
                    .collect(),
                candidate: occupant.state.candidate.clone().filter(|question| {
                    access.may_see(&receiver_key, question) && access.may_see(&seat.key(), question)
                }),
            })
            .collect()
    }

    fn heads_for(&self, receiver: &Seat) -> Vec<HeadPosition> {
        self.seats
            .iter()
            .filter(|(seat, _)| *seat != receiver)
            .filter_map(|(seat, occupant)| {
                Some(HeadPosition {
                    did: seat.did.clone(),
                    position: occupant.state.head?,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "urn:visionclaw:candidate:sha256-12-0000000000aa";
    const OTHER: &str = "urn:visionclaw:candidate:sha256-12-0000000000bb";

    /// The review of pull request 228: two questions that take turns, 420 ms each and 180 ms of
    /// nothing, made everybody who was told of them fetch a hundred times a minute.
    #[test]
    fn a_seat_shows_a_question_only_so_often_and_takes_it_back_at_once() {
        let did = Did::parse(format!("did:nostr:{}", "a1".repeat(32))).unwrap();
        let seat = Seat::new(&did, Surface::Desk);
        let mut roster = Roster::default();
        roster.seat(seat.clone(), "Ada".into(), None);
        let start = Instant::now();
        let says = |roster: &mut Roster, candidate: Option<&str>, ms: u64| {
            let state = ParticipantState {
                selected: Some(7),
                candidate: candidate.map(Into::into),
                ..Default::default()
            };
            roster.update(&seat, state, start + Duration::from_millis(ms));
        };
        let shown = |roster: &Roster| {
            let look = roster.questions()?;
            look.shown.into_iter().next().map(|(_, question)| question)
        };

        let mut changes = Vec::new();
        for turn in 0..100 {
            let at = turn * 600;
            let id = if turn % 2 == 0 { ONE } else { OTHER };
            says(&mut roster, Some(id), at);
            if let Some(id) = shown(&roster) {
                changes.push((at, id));
            }
            says(&mut roster, None, at + 420);
            assert_eq!(shown(&roster), None, "taken back at once");
        }
        assert!(changes.len() <= 30, "{changes:?}");
        let spacing = SHOWN_SPACING.as_millis() as u64;
        assert!(changes.windows(2).all(|two| two[1].0 - two[0].0 >= spacing));

        // The last word stands when its turn comes, and the rest of what was said does at once.
        let from = 100_000;
        says(&mut roster, Some(ONE), from);
        says(&mut roster, Some(OTHER), from + 100);
        assert_eq!(
            shown(&roster),
            None,
            "no longer that one, and not yet this one"
        );
        assert!(roster.nodes().contains(&7));
        // Nor does leaving and coming back make it sooner.
        roster.leave(&seat);
        roster.seat(seat.clone(), "Ada".into(), None);
        says(&mut roster, Some(OTHER), from + 500);
        assert_eq!(shown(&roster), None);
        roster.show_what_is_due(start + Duration::from_millis(from + spacing));
        assert_eq!(shown(&roster).as_deref(), Some(OTHER));
        // To say it again with a hand moved changes nothing.
        says(&mut roster, Some(OTHER), from + spacing + 100);
        assert_eq!(shown(&roster).as_deref(), Some(OTHER));
    }
}
