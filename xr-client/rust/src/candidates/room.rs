//! Questions that are open in the shared room (ADR-2282, point 7): the one the wearer shows it, and
//! those that others do.
//!
//! The room gives identifiers and no more. What one asks is fetched here with this headset's own
//! key, so the server decides for this wearer alone what they may see. Of the answer only the
//! question and the recorded links that led to it are kept, for its mark: nothing that a verdict of theirs had opened, and no text. If the answer is
//! that there is no such question, nothing shows that one was named.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use visionclaw_candidate::{CandidateId, Path, Question, RoomCode, Token};

use super::state::{asked_in, Request, ROUTE};

const OK: i64 = 200;
const FORBIDDEN: i64 = 403;
const NOT_FOUND: i64 = 404;

/// How many questions the room, all of it together, can make this headset fetch in
/// [`ROOM_FETCH_SPAN`]. The server lets a person make 120 requests a minute from all their devices,
/// so a desk and a headset that both use this up leave two thirds of them for what the person does.
/// What they do is not counted here.
pub const ROOM_FETCHES: usize = 20;
const ROOM_FETCH_SPAN: Duration = Duration::from_secs(60);
/// How long an answer is kept after nobody shows the question any more: one that comes back costs
/// nothing.
const KEPT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq)]
enum Answer {
    Asks(Question, Vec<Path>),
    /// There is no such question for this wearer.
    Gone,
    /// No answer that this headset understands. It is told of, and opening it asks again.
    Unknown,
    /// Not asked for yet, because the room has used up [`ROOM_FETCHES`]. Opening it reads it.
    Unread,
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
    /// Since when nobody shows it, for each answer that is kept all the same.
    left: HashMap<CandidateId, Instant>,
    asking: Option<CandidateId>,
    /// When this headset fetched something because of a room, whichever room that was.
    spent: VecDeque<Instant>,
}

impl InRoom {
    /// The wearer is in this room now, or in none. Being in another one shows it nothing yet.
    pub fn set_room(&mut self, room: Option<Token>) -> bool {
        if room == self.room {
            return false;
        }
        *self = Self {
            room,
            spent: std::mem::take(&mut self.spent),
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
    pub fn heard(&mut self, theirs: Vec<Theirs>, now: Instant) -> bool {
        if self.room.is_none() || theirs == self.theirs {
            return false;
        }
        self.theirs = theirs;
        let theirs = &self.theirs;
        let left = &mut self.left;
        self.answers.retain(|id, answer| {
            let shown = theirs.iter().any(|t| t.id == *id);
            let since = left.get(id).copied();
            if shown {
                left.remove(id);
            } else {
                left.entry(id.clone()).or_insert(now);
            }
            let old = since.is_some_and(|since| now.duration_since(since) >= KEPT);
            !old && (shown || *answer != Answer::Unread)
        });
        let answers = &self.answers;
        left.retain(|id, _| answers.contains_key(id));
        true
    }

    /// In how long [`Self::ask`] has something to do; `None` if nothing is to be asked for.
    pub fn asks_in(&mut self, now: Instant) -> Option<Duration> {
        if self.asking.is_some() {
            return None;
        }
        self.unasked()?;
        // One that nothing is known of is told of as unread, without waiting.
        let new = |t: &Theirs| !self.answers.contains_key(&t.id);
        if self.theirs.iter().any(new) {
            return Some(Duration::ZERO);
        }
        Some(self.until_next(now))
    }

    /// How long until the room may cause another request.
    fn until_next(&mut self, now: Instant) -> Duration {
        let spent = |at: &Instant| ROOM_FETCH_SPAN.saturating_sub(now.duration_since(*at));
        while self.spent.front().is_some_and(|at| spent(at).is_zero()) {
            self.spent.pop_front();
        }
        match self.spent.front() {
            Some(first) if self.spent.len() >= ROOM_FETCHES => spent(first),
            _ => Duration::ZERO,
        }
    }

    fn unasked(&self) -> Option<&CandidateId> {
        let ids = self.theirs.iter().map(|t| &t.id);
        ids.into_iter()
            .find(|id| matches!(self.answers.get(*id), None | Some(Answer::Unread)))
    }

    /// The next request, if there is one to make. Where the room has used up what it may cause, the
    /// questions left are told of unread.
    pub fn ask(&mut self, now: Instant) -> Option<Request> {
        if self.asking.is_some() {
            return None;
        }
        let id = self.unasked()?.clone();
        if !self.until_next(now).is_zero() {
            for theirs in &self.theirs {
                let answer = self.answers.entry(theirs.id.clone());
                answer.or_insert(Answer::Unread);
            }
            return None;
        }
        let path = format!("{ROUTE}/{}", id.as_str());
        self.spent.push_back(now);
        self.asking = Some(id);
        Some(Request {
            method: "GET",
            path,
            body: String::new(),
        })
    }

    /// The answer to it: its status (0 if none came) and its text.
    pub fn answered(&mut self, status: i64, text: &str, now: Instant) {
        let Some(id) = self.asking.take() else {
            return;
        };
        // Taken back while it was asked for. It may come back.
        if self.theirs.iter().all(|t| t.id != id) {
            self.left.insert(id.clone(), now);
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
        let Some(who) = who else {
            return String::new();
        };
        let words = code.wording().replacen("{who}", &who.who, 1);
        let unread = open.is_none() && self.answers.get(&who.id) == Some(&Answer::Unread);
        if unread {
            format!("{words} {}", RoomCode::Unread.wording())
        } else {
            words
        }
    }
}
