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
//! known here, and nothing is ever said of a verdict.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use actix::{Message, Recipient};
use visionclaw_xr_presence::{Did, HeadPosition, Participant, ParticipantState, Surface};

use crate::services::node_sight::Sight;
use crate::services::question_sight::{QuestionAccess, QuestionLook};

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
    state: ParticipantState,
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
    pub(super) fn update(&mut self, seat: &Seat, state: ParticipantState) {
        if let Some(occupant) = self.seats.get_mut(seat) {
            occupant.understands = true;
            occupant.state = state.checked();
            if !seat.headset {
                occupant.state.head = None;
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
