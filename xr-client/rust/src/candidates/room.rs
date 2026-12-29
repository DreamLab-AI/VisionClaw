//! Questions that are open in the shared room (ADR-2282, point 7): the one the wearer shows it, and
//! those that others do.
//!
//! The room gives identifiers and no more. What one asks is fetched here with this headset's own
//! key, so the server decides for this wearer alone what they may see. Of the answer only the
//! question and the recorded links that led to it are kept, for its mark: nothing that a verdict of theirs had opened, and no text. If the answer is
//! that there is no such question, nothing shows that one was named.

use std::collections::HashMap;

use visionclaw_candidate::{CandidateId, Path, Question, RoomCode, Token};

use super::state::{asked_in, Request, ROUTE};

const OK: i64 = 200;
const FORBIDDEN: i64 = 403;
const NOT_FOUND: i64 = 404;

#[derive(Debug, Clone, PartialEq)]
enum Answer {
    Asks(Question, Vec<Path>),
    /// There is no such question for this wearer.
    Gone,
    /// No answer that this headset understands. It is told of, and opening it asks again.
    Unknown,
}

/// A question that somebody else shows the room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theirs {
    pub id: CandidateId,
    /// By name.
    pub who: String,
}

#[derive(Debug, Default)]
pub struct InRoom {
    room: Option<Token>,
    shown: Option<CandidateId>,
    theirs: Vec<Theirs>,
    answers: HashMap<CandidateId, Answer>,
    asking: Option<CandidateId>,
}

impl InRoom {
    /// The wearer is in this room now, or in none. Being in another one shows it nothing yet.
    pub fn set_room(&mut self, room: Option<Token>) -> bool {
        if room == self.room {
            return false;
        }
        *self = Self {
            room,
            ..Self::default()
        };
        true
    }

    /// Goes with a verdict given now.
    pub fn room(&self) -> Option<&Token> {
        self.room.as_ref()
    }

    /// The question that the room is to be told is open here.
    pub fn shown(&self) -> Option<&CandidateId> {
        self.shown.as_ref()
    }

    /// Shows the room that the question `open` is open, or takes that back.
    pub fn toggle(&mut self, open: Option<&CandidateId>) {
        self.shown = match (&self.shown, &self.room) {
            (None, Some(_)) => open.cloned(),
            _ => None,
        };
    }

    /// Takes back what is shown once the wearer is at another question than that, or at none.
    /// `at` stays the same while a verdict on it is sent, refused or looked up: were it taken back
    /// then, the room could tell that one was given.
    pub fn tidy(&mut self, at: Option<&CandidateId>) {
        if self.shown.as_ref() != at {
            self.shown = None;
        }
    }

    /// What the others show now. True if that is something else than before.
    pub fn heard(&mut self, theirs: Vec<Theirs>) -> bool {
        if self.room.is_none() || theirs == self.theirs {
            return false;
        }
        self.theirs = theirs;
        // One that nobody shows any more is forgotten, and asked for anew the next time.
        let theirs = &self.theirs;
        self.answers
            .retain(|id, _| theirs.iter().any(|t| t.id == *id));
        true
    }

    /// Whether a question that somebody shows is still to be asked for.
    pub fn wants_to_ask(&self) -> bool {
        self.asking.is_none() && self.unasked().is_some()
    }

    fn unasked(&self) -> Option<&CandidateId> {
        let ids = self.theirs.iter().map(|t| &t.id);
        ids.into_iter().find(|id| !self.answers.contains_key(id))
    }

    /// The next request, if there is one to make.
    pub fn ask(&mut self) -> Option<Request> {
        if self.asking.is_some() {
            return None;
        }
        let id = self.unasked()?.clone();
        let path = format!("{ROUTE}/{}", id.as_str());
        self.asking = Some(id);
        Some(Request {
            method: "GET",
            path,
            body: String::new(),
        })
    }

    /// The answer to it: its status (0 if none came) and its text.
    pub fn answered(&mut self, status: i64, text: &str) {
        let Some(id) = self.asking.take() else {
            return;
        };
        // Taken back while it was asked for.
        if self.theirs.iter().all(|t| t.id != id) {
            return;
        }
        let answer = match status {
            OK => asked_in(&id, text).map_or(Answer::Unknown, |(q, paths)| Answer::Asks(q, paths)),
            NOT_FOUND | FORBIDDEN => Answer::Gone,
            _ => Answer::Unknown,
        };
        self.answers.insert(id, answer);
    }

    /// The first question of somebody else's that this wearer may see, or about which nobody knows.
    pub fn theirs(&self) -> Option<&Theirs> {
        let there = |t: &&Theirs| !matches!(self.answers.get(&t.id), None | Some(Answer::Gone));
        self.theirs.iter().find(there)
    }

    /// The first of them of which it is known what it asks, for its mark, with the recorded links that
    /// led to it.
    pub fn question(&self) -> Option<(&Question, &[Path])> {
        self.theirs
            .iter()
            .find_map(|t| match self.answers.get(&t.id) {
                Some(Answer::Asks(question, paths)) => Some((question, &paths[..])),
                _ => None,
            })
    }

    /// What the page says of others: of the question `open` here, or of any.
    pub fn words(&self, open: Option<&CandidateId>) -> String {
        let (who, code) = match open {
            Some(id) => (self.theirs.iter().find(|t| t.id == *id), RoomCode::TheySame),
            None => (self.theirs(), RoomCode::TheyShow),
        };
        who.map_or(String::new(), |t| {
            code.wording().replacen("{who}", &t.who, 1)
        })
    }
}
