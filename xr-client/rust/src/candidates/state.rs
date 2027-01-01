//! The state machine: absent, unavailable, list, blind, pending, revealed, conflict.
//!
//! It is given presses and answers and returns the request to send next, if any. One request is
//! under way at a time, and an answer nobody waits for is dropped.

use visionclaw_candidate::{
    CandidateBlind, CandidateId, CandidateList, CandidateListItem, CandidateReply,
    CandidateRevealed, ConflictCode, Path, Question, Refusal, RefusalCode, Token, Verdict,
    VerdictConflict, VerdictRequest,
};

/// Where the routes are, under the server's origin.
pub const ROUTE: &str = "/api/candidates";
/// Questions asked for at a time: the server's own default. More come as the wearer gets there.
pub const LIST_LIMIT: usize = 20;

const OK: i64 = 200;
const UNAUTHORISED: i64 = 401;
const FORBIDDEN: i64 = 403;
const NOT_FOUND: i64 = 404;
const CONFLICT: i64 = 409;
const TOO_LARGE: i64 = 413;
const NOT_PROCESSABLE: i64 = 422;
const TOO_MANY: i64 = 429;
const UNAVAILABLE: i64 = 503;

/// A request to send, signed over its whole address and its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: &'static str,
    /// From the origin on, with the query.
    pub path: String,
    /// Empty for a GET.
    pub body: String,
}

/// Why nothing can be shown although the server has the feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// 503: a first sync, or a check of the pages that cannot be made.
    Busy,
    /// No answer.
    Lost,
    /// An answer in words or codes this version does not know. It is not shown half.
    NotUnderstood,
}

/// What the wearer is told once, beside the state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    Gone,
    /// A verdict was not stored. The reason stays until the wearer goes on, also where the question
    /// had to be asked for again.
    NotStored(ConflictCode),
    Refused,
    /// The server's own code for it.
    RefusedAs(RefusalCode),
    NoMoreNow,
    /// More of the list came, and none of it is about the page that the list is narrowed to.
    NoneOfThese,
}

/// A question after the wearer's own verdict. Made only from a reply that has one of theirs in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Revealed(CandidateRevealed);

impl Revealed {
    /// `None` if no verdict of the reply is the wearer's own: then nothing may be shown.
    pub fn after_own_verdict(reply: CandidateRevealed) -> Option<Self> {
        reply.verdicts.iter().any(|v| v.own).then_some(Self(reply))
    }

    pub fn get(&self) -> &CandidateRevealed {
        &self.0
    }

    /// The latest of the wearer's own verdicts.
    pub fn own(&self) -> Verdict {
        let own = self.0.verdicts.iter().filter(|v| v.own);
        // The later of two in one second is the revision.
        own.max_by_key(|v| (v.given_at, v.revision))
            .map(|v| v.verdict)
            .expect("checked when this was made")
    }
}

/// What a verdict on its way was given on.
#[derive(Debug, Clone, PartialEq)]
pub enum Judged {
    First(CandidateBlind),
    Again(Revealed),
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// No such feature here, or not known yet. Nothing is shown at all.
    Absent,
    Unavailable(Why),
    /// One question of the list, not opened.
    List,
    Blind(CandidateBlind),
    Pending {
        on: Judged,
        verdict: Verdict,
    },
    Revealed(Revealed),
    /// The evidence changed before the verdict arrived, which was not stored. This is the new one.
    Conflict(CandidateBlind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Awaited {
    /// The first page of the list.
    List,
    /// The next page. `go` to its first question then, unless the wearer has changed meanwhile which
    /// questions the list has, and `open` it, which is never so in a narrowed list.
    More {
        go: bool,
        open: bool,
    },
    Question(CandidateId),
    Verdict,
    /// The list once more, after a question was not found: whether the feature is still there. A
    /// person who has lost the role gets the same 404 for a question as for one that was erased.
    StillThere,
}

#[derive(Debug)]
pub struct Machine {
    state: State,
    items: Vec<CandidateListItem>,
    more: bool,
    at: usize,
    /// The page selected in the graph, by its name. It stays over a new connection, because the
    /// selection does, and is sent nowhere from here.
    page: Option<String>,
    /// The list is narrowed to the questions about that page (ADR-2282, point 9).
    about: bool,
    /// A question that is open and not in the list: from the room and not in what was read of it, or
    /// not about the page that the list is narrowed to. The wearer keeps their place meanwhile.
    visiting: Option<CandidateId>,
    awaited: Option<Awaited>,
    said: Option<Said>,
}

impl Default for Machine {
    fn default() -> Self {
        Self {
            state: State::Absent,
            items: Vec::new(),
            more: false,
            at: 0,
            page: None,
            about: false,
            visiting: None,
            awaited: None,
            said: None,
        }
    }
}

impl Machine {
    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn said(&self) -> Option<Said> {
        self.said
    }

    /// The question of the list the wearer is at.
    pub fn item(&self) -> Option<&CandidateListItem> {
        self.items.get(self.at).filter(|item| self.lists(item))
    }

    /// Its place in the list, from 0. Among the questions about the page if the list has only those.
    pub fn at(&self) -> usize {
        let before = self.items.iter().take(self.at);
        before.filter(|item| self.lists(item)).count()
    }

    /// Whether no question was read: there is none, or not for this wearer.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Whether the list has only the questions about the selected page.
    pub fn is_narrowed(&self) -> bool {
        self.about && self.page.is_some()
    }

    /// How many of the questions read so far are about the selected page, and whether the server has
    /// more to read. `None` without such a page or any question.
    pub fn about_page(&self) -> Option<(usize, bool)> {
        let page = self.page.as_deref()?;
        let those = self.items.iter().filter(|item| is_about(item, page));
        (!self.items.is_empty()).then(|| (those.count(), self.more))
    }

    /// Whether `item` is in the list as the wearer has it now.
    fn lists(&self, item: &CandidateListItem) -> bool {
        match &self.page {
            Some(page) if self.about => is_about(item, page),
            _ => true,
        }
    }

    /// The question of the list after the one the wearer is at, or before it.
    fn neighbour(&self, forward: bool) -> Option<usize> {
        let listed = |i: &usize| self.lists(&self.items[*i]);
        if forward {
            (self.at + 1..self.items.len()).find(listed)
        } else {
            (0..self.at.min(self.items.len())).rev().find(listed)
        }
    }

    /// Puts the wearer at a question that the list has: the one they are at, or else the next one, or
    /// else the last one before it.
    fn seat(&mut self) {
        if self.item().is_none() {
            let there = self.neighbour(true).or_else(|| self.neighbour(false));
            self.at = there.unwrap_or(self.at);
        }
    }

    pub fn is_waiting(&self) -> bool {
        self.awaited.is_some()
    }

    pub fn has_previous(&self) -> bool {
        self.may_move() && self.neighbour(false).is_some()
    }

    /// Whether there is a next one to go to. In the whole list that may be one the server has yet to
    /// give. A narrowed list ends at its last question: going on from there would ask for more sooner
    /// than the whole list does, so that takes a press of its own ([`Self::read_more`]).
    pub fn has_next(&self) -> bool {
        let more = self.more && !self.items.is_empty() && !self.is_narrowed();
        self.may_move() && (more || self.neighbour(true).is_some())
    }

    /// Whether the narrowed list offers to read more of the whole one, as the desk does.
    pub fn has_more(&self) -> bool {
        self.state == State::List && self.is_narrowed() && self.more && !self.items.is_empty()
    }

    /// Whether what is shown is not the question of the list that the wearer is at.
    pub fn is_visiting(&self) -> bool {
        self.visiting.is_some()
    }

    /// The question that the wearer has opened: also while it is asked for, cannot be shown, or a
    /// verdict on it is on its way.
    pub fn opened(&self) -> Option<&CandidateId> {
        if let Some(open) = self.open() {
            return Some(&open.id);
        }
        match (&self.awaited, &self.state) {
            (Some(Awaited::Question(id)), _) => Some(id),
            (_, State::Unavailable(_)) => {
                let listed = self.item().map(|item| &item.id);
                self.visiting.as_ref().or(listed)
            }
            _ => None,
        }
    }

    /// The question that is open, and so marked on its nodes, and the recorded links that led to it.
    pub fn open_question(&self) -> Option<(&Question, &[Path])> {
        self.open().map(|open| (&open.question, &open.paths[..]))
    }

    pub fn open(&self) -> Option<&CandidateBlind> {
        match &self.state {
            State::Absent | State::Unavailable(_) | State::List => None,
            State::Blind(blind) | State::Conflict(blind) => Some(blind),
            State::Pending { on, .. } => Some(match on {
                Judged::First(blind) => blind,
                Judged::Again(revealed) => &revealed.0.candidate,
            }),
            State::Revealed(revealed) => Some(&revealed.0.candidate),
        }
    }

    /// Whether the wearer may leave what is shown. A verdict on its way is waited for, and one
    /// question that cannot be shown does not keep them from the others.
    fn may_move(&self) -> bool {
        match self.state {
            State::Absent | State::Pending { .. } => false,
            State::Unavailable(_) => !self.items.is_empty() || self.is_visiting(),
            _ => true,
        }
    }

    // --- what the wearer and the connection do ------------------------------------------

    /// A new connection: asks once whether the server has the feature.
    pub fn connected(&mut self) -> Request {
        self.disconnected();
        self.ask_list()
    }

    pub fn disconnected(&mut self) {
        *self = Self {
            page: self.page.take(),
            ..Self::default()
        };
    }

    /// The page selected in the graph now, or none. Without one the list has all questions again, and
    /// so has it when the next one is selected. True if something that is shown may be different.
    pub fn select_page(&mut self, page: Option<String>) -> bool {
        let page = page.filter(|page| !page.is_empty());
        if page == self.page {
            return false;
        }
        let about = self.about && page.is_some();
        self.relist(page, about);
        self.state != State::Absent
    }

    /// Narrows the list to the questions about the selected page, or gives all of them again.
    pub fn show_about(&mut self, about: bool) {
        if self.page.is_some() && *self.state() != State::Absent {
            let page = self.page.clone();
            self.relist(page, about);
        }
    }

    /// Changes which questions the list has. One that is open stays open, also if the list has it no
    /// more: were it closed, the room would be told. While the list has all of them, before and after,
    /// a selection changes nothing at all.
    fn relist(&mut self, page: Option<String>, about: bool) {
        let was = self.is_narrowed();
        let opened = self.opened().cloned();
        (self.page, self.about) = (page, about);
        if !was && !self.is_narrowed() {
            return;
        }
        // What was said of the list as it was. A verdict that was not stored is said of the question.
        if opened.is_none() || self.said == Some(Said::NoneOfThese) {
            self.said = None;
        }
        if let Some(Awaited::More { go, .. }) = &mut self.awaited {
            *go = false;
        }
        match opened {
            Some(id) => self.visit(id),
            None => self.seat(),
        }
    }

    /// `id` is open: at its place if the list has it, else beside the list.
    fn visit(&mut self, id: CandidateId) {
        let mut items = self.items.iter();
        match items.position(|item| item.id == id && self.lists(item)) {
            Some(at) => (self.at, self.visiting) = (at, None),
            None => self.visiting = Some(id),
        }
    }

    /// To the next question or the one before. If one is open, the other is opened.
    pub fn step(&mut self, forward: bool) -> Option<Request> {
        let may = if forward {
            self.has_next()
        } else {
            self.has_previous()
        };
        // A page of the list on its way is let arrive: a second press would ask for it again.
        let list = matches!(
            self.awaited,
            Some(Awaited::More { .. } | Awaited::StillThere)
        );
        if !may || list {
            return None;
        }
        self.said = None;
        let opened = self.open().is_some() || matches!(self.awaited, Some(Awaited::Question(_)));
        let Some(to) = self.neighbour(forward) else {
            return self.ask_more(opened);
        };
        self.at = to;
        self.state = State::List;
        self.visiting = None;
        self.awaited = None;
        if opened {
            self.open_item()
        } else {
            None
        }
    }

    /// Reads more of the list while it is narrowed. The wearer comes to the first of the new questions
    /// that is about the page, if one is. It is not opened: the server would see which one was.
    pub fn read_more(&mut self) -> Option<Request> {
        if !self.has_more() || self.awaited.is_some() {
            return None;
        }
        self.said = None;
        self.ask_more(false)
    }

    /// Opens the question of the list the wearer is at.
    pub fn open_item(&mut self) -> Option<Request> {
        if self.state != State::List || self.awaited.is_some() {
            return None;
        }
        let id = self.item()?.id.clone();
        self.said = None;
        Some(self.ask_question(id))
    }

    /// Opens the question `id`, which somebody shows the room. Not from a question that is open,
    /// nor while the list is on its way.
    pub fn open_from_room(&mut self, id: &CandidateId) -> Option<Request> {
        let free = matches!(self.state, State::List | State::Unavailable(_));
        if !free || self.awaited.is_some() {
            return None;
        }
        self.state = State::List;
        self.said = None;
        self.visit(id.clone());
        Some(self.ask_question(id.clone()))
    }

    /// Back to the list. Not while a verdict is on its way.
    pub fn close(&mut self) {
        if self.may_move() {
            self.state = State::List;
            self.visiting = None;
            self.awaited = None;
            self.said = None;
            self.seat();
        }
    }

    /// Asks again for what could not be shown, or for a list that was empty.
    pub fn again(&mut self) -> Option<Request> {
        let ask = match self.state {
            State::Unavailable(_) => true,
            State::List => self.items.is_empty(),
            _ => false,
        };
        if !ask || self.awaited.is_some() {
            return None;
        }
        if self.state == State::List {
            self.said = None;
        }
        let listed = self.item().map(|item| item.id.clone());
        Some(match self.visiting.clone().or(listed) {
            Some(id) => self.ask_question(id),
            None => self.ask_list(),
        })
    }

    /// Whether a verdict given now is the wearer's first on this question; `None` if none can be.
    pub fn first_verdict(&self) -> Option<bool> {
        match self.state {
            State::Blind(_) | State::Conflict(_) => Some(true),
            State::Revealed(_) => Some(false),
            _ => None,
        }
        .filter(|_| self.awaited.is_none())
    }

    /// Sends the wearer's verdict on the open question: the first, or a revision after it.
    /// `room`: the shared room the wearer is in, which the server checks.
    pub fn give(&mut self, verdict: Verdict, room: Option<&Token>) -> Option<Request> {
        let revision = !self.first_verdict()?;
        let (on, open) = match std::mem::replace(&mut self.state, State::List) {
            State::Blind(blind) | State::Conflict(blind) => (Judged::First(blind.clone()), blind),
            State::Revealed(revealed) => {
                let open = revealed.0.candidate.clone();
                (Judged::Again(revealed), open)
            }
            other => {
                self.state = other;
                return None;
            }
        };
        let body = VerdictRequest {
            verdict,
            basis: open.basis,
            revision,
            room: room.cloned(),
        };
        self.state = State::Pending { on, verdict };
        self.said = None;
        self.awaited = Some(Awaited::Verdict);
        Some(Request {
            method: "POST",
            path: format!("{ROUTE}/{}/verdicts", open.id.as_str()),
            body: serde_json::to_string(&body).expect("codes and digests are always written"),
        })
    }

    // --- what the server says ----------------------------------------------------------

    /// The answer to the request under way: its status (0 if none came) and its text.
    pub fn answered(&mut self, status: i64, text: &str) -> Option<Request> {
        match self.awaited.take()? {
            Awaited::List => self.list_came(status, text),
            Awaited::More { go, open } => return self.more_came(go, open, status, text),
            Awaited::Question(id) => return self.question_came(&id, status, text),
            Awaited::Verdict => return self.verdict_came(status, text),
            Awaited::StillThere => {
                if matches!(status, FORBIDDEN | NOT_FOUND) {
                    self.disconnected();
                }
            }
        }
        None
    }

    fn ask(&mut self, awaited: Awaited, path: String) -> Request {
        self.awaited = Some(awaited);
        Request {
            method: "GET",
            path,
            body: String::new(),
        }
    }

    fn ask_list(&mut self) -> Request {
        self.ask(Awaited::List, format!("{ROUTE}?limit={LIST_LIMIT}"))
    }

    fn ask_more(&mut self, open: bool) -> Option<Request> {
        let after = &self.items.last()?.id;
        let path = format!("{ROUTE}?after={}&limit={LIST_LIMIT}", after.as_str());
        Some(self.ask(Awaited::More { go: true, open }, path))
    }

    fn ask_question(&mut self, id: CandidateId) -> Request {
        let path = format!("{ROUTE}/{}", id.as_str());
        self.ask(Awaited::Question(id), path)
    }

    fn list_came(&mut self, status: i64, text: &str) {
        self.state = match status {
            OK => match serde_json::from_str::<CandidateList>(text) {
                Ok(list) => {
                    (self.items, self.more, self.at) = (list.items, list.more, 0);
                    State::List
                }
                // Something else than a list is another server's page, not this feature.
                Err(_) if !is_a_list(text) => State::Absent,
                Err(_) => State::Unavailable(Why::NotUnderstood),
            },
            UNAVAILABLE if refusal(text) == Some(RefusalCode::Unavailable) => {
                State::Unavailable(Why::Busy)
            }
            // Asked again by the wearer, who knows of the feature. The first time, nobody does.
            0 if matches!(self.state, State::Unavailable(_)) => State::Unavailable(Why::Lost),
            _ => State::Absent,
        };
    }

    fn more_came(&mut self, go: bool, open: bool, status: i64, text: &str) -> Option<Request> {
        let list = (status == OK).then(|| serde_json::from_str::<CandidateList>(text));
        match list {
            Some(Ok(list)) => {
                self.more = list.more;
                let known = self.items.len();
                for item in list.items {
                    if self.items.iter().all(|had| had.id != item.id) {
                        self.items.push(item);
                    }
                }
                if self.items.len() == known {
                    self.said = Some(Said::NoMoreNow);
                    return None;
                }
                if !go {
                    if self.opened().is_none() {
                        self.seat();
                    }
                    return None;
                }
                let new = (known..self.items.len()).find(|&i| self.lists(&self.items[i]));
                let Some(new) = new else {
                    self.said = Some(Said::NoneOfThese);
                    return None;
                };
                self.at = new;
                self.visiting = None;
                self.state = State::List;
                open.then(|| self.open_item()).flatten()
            }
            None if matches!(status, FORBIDDEN | NOT_FOUND) => {
                self.disconnected();
                None
            }
            _ => {
                self.said = Some(Said::NoMoreNow);
                None
            }
        }
    }

    fn question_came(&mut self, id: &CandidateId, status: i64, text: &str) -> Option<Request> {
        self.state = match status {
            OK => shown(id, text).unwrap_or(State::Unavailable(Why::NotUnderstood)),
            NOT_FOUND => return Some(self.gone(id)),
            FORBIDDEN => {
                self.disconnected();
                return None;
            }
            _ => State::Unavailable(why(status)),
        };
        None
    }

    fn verdict_came(&mut self, status: i64, text: &str) -> Option<Request> {
        let State::Pending { on, .. } = std::mem::replace(&mut self.state, State::List) else {
            return None;
        };
        let (first, id) = match &on {
            Judged::First(blind) => (true, blind.id.clone()),
            Judged::Again(revealed) => (false, revealed.0.candidate.id.clone()),
        };
        let conflict = (status == CONFLICT).then(|| serde_json::from_str(text));
        match (status, conflict) {
            (OK, _) => {
                self.state = match shown(&id, text) {
                    Some(State::Revealed(revealed)) => State::Revealed(revealed),
                    _ => State::Unavailable(Why::NotUnderstood),
                };
            }
            (_, Some(Ok(VerdictConflict::BasisChanged { candidate })))
                if first && candidate.id == id =>
            {
                self.said = Some(Said::NotStored(ConflictCode::BasisChanged));
                self.state = State::Conflict(*candidate);
            }
            // Everything else that conflicts is settled by looking at the question again. It may
            // be revealed now, or blind again if the verdicts were erased somewhere else.
            (_, Some(Ok(conflict))) => {
                self.said = Some(Said::NotStored(conflict.code()));
                return Some(self.ask_question(id));
            }
            (NOT_FOUND, _) => return Some(self.gone(&id)),
            // Without a code it is the server's answer to a write on any path: the role went.
            (FORBIDDEN, _) if refusal(text).is_none() => self.disconnected(),
            (UNAUTHORISED | FORBIDDEN | TOO_LARGE | NOT_PROCESSABLE, _) => {
                self.said = Some(refusal(text).map_or(Said::Refused, Said::RefusedAs));
                self.state = match on {
                    Judged::First(blind) => State::Blind(blind),
                    Judged::Again(revealed) => State::Revealed(revealed),
                };
            }
            // It may or may not have been stored: asking again shows which.
            _ => self.state = State::Unavailable(why(status)),
        }
        None
    }

    /// The question is not there any more, or nothing is for this person. The list tells which, as at
    /// the desk; the wearer keeps their place in it.
    fn gone(&mut self, id: &CandidateId) -> Request {
        if let Some(i) = self.items.iter().position(|item| item.id == *id) {
            self.items.remove(i);
            self.at = i.min(self.items.len().saturating_sub(1));
        }
        self.state = State::List;
        self.visiting = None;
        self.seat();
        self.said = Some(Said::Gone);
        self.ask(Awaited::StillThere, format!("{ROUTE}?limit={LIST_LIMIT}"))
    }
}

/// Whether the question names `page`, in its claim too: the pages that its mark would ring.
fn is_about(item: &CandidateListItem, page: &str) -> bool {
    item.question.named_pages().any(|p| p.as_str() == page)
}

fn why(status: i64) -> Why {
    match status {
        0 => Why::Lost,
        UNAVAILABLE | TOO_MANY => Why::Busy,
        _ => Why::NotUnderstood,
    }
}

/// The state that a reply about `id` puts the machine in; `None` if it is not one, is about another
/// question, or reveals what this person has not judged. What the parser said of a reply is not
/// kept, because it may quote it.
fn shown(id: &CandidateId, text: &str) -> Option<State> {
    let (state, about) = match serde_json::from_str(text).ok()? {
        CandidateReply::Blind(blind) => {
            let about = blind.id.clone();
            (State::Blind(blind), about)
        }
        CandidateReply::Revealed(revealed) => {
            let about = revealed.candidate.id.clone();
            (
                State::Revealed(Revealed::after_own_verdict(revealed)?),
                about,
            )
        }
    };
    (about == *id).then_some(state)
}

/// What a reply about `id` asks and the recorded links that led to it, and nothing else of it; `None`
/// if it is not one.
pub fn asked_in(id: &CandidateId, text: &str) -> Option<(Question, Vec<Path>)> {
    let candidate = match shown(id, text)? {
        State::Blind(blind) => blind,
        State::Revealed(revealed) => revealed.0.candidate,
        _ => return None,
    };
    Some((candidate.question, candidate.paths))
}

fn is_a_list(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text).is_ok_and(|v| v["items"].is_array())
}

fn refusal(text: &str) -> Option<RefusalCode> {
    serde_json::from_str::<Refusal>(text).ok().map(|r| r.error)
}
