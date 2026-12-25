//! A spoken task for an agent, and the gate in front of it (ADR-2262, decision 11).
//!
//! Asking makes a proposal, which starts nothing. Only a second message that names the
//! proposal sends it, once, within [`PROPOSAL_LIFE`], from the same user on the same
//! socket, and it sends the text the proposal holds: the confirmation carries none.
//!
//! What a confirmed task is sent to is behind [`TaskReceiver`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use nostr_bbs_core::{has_visible_text, is_refused_request_char};
use serde::Serialize;

/// How long a proposal waits for its confirmation.
pub const PROPOSAL_LIFE: Duration = Duration::from_secs(60);
/// As long as the longest text the recogniser gives.
pub const MAX_TASK_CHARS: usize = 400;

/// What somebody asks of an agent. Has no `Debug`, so that the words stay out of logs.
#[derive(Clone, PartialEq, Eq)]
pub struct Task {
    /// Given at the proposal and carried through to the receiver, which can tell a
    /// repeat by it.
    pub id: String,
    /// The key the socket signed in with: a headset's own.
    pub asker: String,
    /// The agent's public key (hex).
    pub agent: String,
    pub agent_name: String,
    /// The words, exactly as shown and as sent.
    pub text: String,
}

/// Where a task would go, as shown with the proposal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Destination {
    /// The board's title.
    pub board: String,
    /// The name of the agent's column on it.
    pub column: String,
    /// Everything a change of which makes it another destination.
    #[serde(skip)]
    pub binding: Vec<String>,
}

/// Why nothing was sent. The message is for the wearer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NotSent {
    pub code: &'static str,
    pub message: String,
}

impl NotSent {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// How a confirmed task stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum TaskStanding {
    /// The asker's own signer has been asked. Nothing has been sent.
    AwaitingSigner,
    /// The forum's relay has accepted it. Not that anybody has begun it.
    Sent { event: String },
    /// Signed, but the relay refused it or did not answer. Kept as it was signed, and
    /// sent again only when the asker says so.
    Kept(NotSent),
    /// The asker's signer has been asked to take the task's card off the board again.
    TakingBack,
    /// Nothing was sent, or nothing will be any more.
    NotSent(NotSent),
}

/// A task that has been confirmed, for whoever connects again to ask about.
#[derive(Clone, Serialize)]
pub struct Confirmed {
    #[serde(rename = "proposal")]
    pub id: String,
    pub agent: String,
    #[serde(flatten)]
    pub standing: TaskStanding,
}

/// What takes a confirmed task to an agent.
#[async_trait(?Send)]
pub trait TaskReceiver: Send + Sync {
    /// Where `task` would go, or why it cannot be sent. Asked before it is shown, and
    /// again by [`send`](Self::send).
    async fn destination(&self, task: &Task) -> Result<Destination, NotSent>;
    /// Send `task` to the destination that was `shown`. Goes on when the asker's
    /// connection is lost: they may be holding their phone to sign it.
    async fn send(&self, task: Task, shown: Destination) -> TaskStanding;
    /// The asker's last confirmed task.
    fn last(&self, asker: &str) -> Option<Confirmed>;
    /// Send a [`TaskStanding::Kept`] task again, the same signed events.
    async fn again(&self, asker: &str, id: &str) -> TaskStanding;
    /// Send nothing more of a confirmed task, and take back what it left on the board.
    /// `None` when it is too late or unknown.
    async fn give_up(&self, asker: &str, id: &str) -> Option<TaskStanding>;
    /// Whether this deployment passes tasks on at all.
    fn is_set_up(&self) -> bool {
        true
    }
}

/// The words as a task, if every reader up to the agent will take them. As strict as the
/// strictest, so that nothing shown is refused later for its form.
pub fn task_text(words: &str) -> Result<String, NotSent> {
    let text = words.trim();
    if text.chars().count() > MAX_TASK_CHARS {
        return Err(NotSent::new(
            "task_too_long",
            format!("That is too long. A task may have {MAX_TASK_CHARS} characters."),
        ));
    }
    if !has_visible_text(text) || text.contains(is_refused_request_char) {
        return Err(NotSent::new(
            "task_unreadable",
            "No task was heard. Say it again.",
        ));
    }
    Ok(text.to_string())
}

struct Proposal {
    task: Task,
    to: Destination,
    since: Instant,
}

/// The one open proposal of a socket.
#[derive(Default)]
pub struct Gate {
    open: Option<Proposal>,
}

impl Gate {
    /// Another proposal takes the place of the one before.
    pub fn propose(&mut self, task: Task, to: Destination, now: Instant) {
        self.open = Some(Proposal {
            task,
            to,
            since: now,
        });
    }

    /// The proposal `id`, taken out before anything is done with it, so that it is sent
    /// once at most.
    pub fn confirm(
        &mut self,
        id: &str,
        asker: &str,
        now: Instant,
    ) -> Result<(Task, Destination), NotSent> {
        let Some(open) = self.open.take_if(|open| open.task.id == id) else {
            return Err(NotSent::new(
                "proposal_unknown",
                "That is no longer open, so nothing was sent. Ask again.",
            ));
        };
        if open.task.asker != asker {
            return Err(NotSent::new(
                "proposal_of_another",
                "Somebody else asked for that, so nothing was sent.",
            ));
        }
        if now.duration_since(open.since) >= PROPOSAL_LIFE {
            return Err(NotSent::new(
                "proposal_expired",
                "That took too long, so nothing was sent. Ask again.",
            ));
        }
        Ok((open.task, open.to))
    }

    /// Whether `id` was open. It is not any more.
    pub fn withdraw(&mut self, id: &str) -> bool {
        self.open.take_if(|open| open.task.id == id).is_some()
    }

    pub fn clear(&mut self) {
        self.open = None;
    }
}

fn no_receiver() -> NotSent {
    NotSent::new(
        "tasks_not_configured",
        "Tasks for agents are not set up on this server.",
    )
}

/// The receiver of a deployment that has none.
pub struct NoReceiver;

#[async_trait(?Send)]
impl TaskReceiver for NoReceiver {
    async fn destination(&self, _: &Task) -> Result<Destination, NotSent> {
        Err(no_receiver())
    }

    async fn send(&self, _: Task, _: Destination) -> TaskStanding {
        TaskStanding::NotSent(no_receiver())
    }

    fn last(&self, _: &str) -> Option<Confirmed> {
        None
    }

    async fn again(&self, _: &str, _: &str) -> TaskStanding {
        TaskStanding::NotSent(no_receiver())
    }

    async fn give_up(&self, _: &str, _: &str) -> Option<TaskStanding> {
        None
    }

    fn is_set_up(&self) -> bool {
        false
    }
}

/// How the server holds its receiver.
pub type Receiver = Arc<dyn TaskReceiver>;

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str) -> Task {
        Task {
            id: id.into(),
            asker: "a".into(),
            agent: "b".into(),
            agent_name: "Mira".into(),
            text: "tidy the garden notes".into(),
        }
    }

    fn to() -> Destination {
        Destination {
            board: "Work".into(),
            column: "Mira".into(),
            binding: vec![],
        }
    }

    fn code(r: Result<(Task, Destination), NotSent>) -> &'static str {
        r.err().expect("refused").code
    }

    #[test]
    fn a_proposal_is_confirmed_once_by_its_id() {
        let now = Instant::now();
        let mut gate = Gate::default();
        assert_eq!(code(gate.confirm("1", "a", now)), "proposal_unknown");
        gate.propose(task("1"), to(), now);
        assert_eq!(code(gate.confirm("2", "a", now)), "proposal_unknown");
        // A wrong id has not used it up.
        let (sent, _) = gate.confirm("1", "a", now).ok().unwrap();
        assert!(sent == task("1"));
        assert_eq!(code(gate.confirm("1", "a", now)), "proposal_unknown");
    }

    #[test]
    fn it_ends_with_its_time_another_proposal_and_withdrawal() {
        let now = Instant::now();
        let mut gate = Gate::default();
        gate.propose(task("1"), to(), now);
        assert_eq!(
            code(gate.confirm("1", "a", now + PROPOSAL_LIFE)),
            "proposal_expired"
        );
        assert_eq!(code(gate.confirm("1", "a", now)), "proposal_unknown");
        gate.propose(task("2"), to(), now);
        gate.propose(task("3"), to(), now);
        assert_eq!(code(gate.confirm("2", "a", now)), "proposal_unknown");
        assert!(!gate.withdraw("2"));
        assert!(gate.withdraw("3"));
        assert_eq!(code(gate.confirm("3", "a", now)), "proposal_unknown");
    }

    #[test]
    fn another_user_neither_sends_it_nor_leaves_it_open() {
        let now = Instant::now();
        let mut gate = Gate::default();
        gate.propose(task("1"), to(), now);
        assert_eq!(code(gate.confirm("1", "x", now)), "proposal_of_another");
        assert_eq!(code(gate.confirm("1", "a", now)), "proposal_unknown");
    }

    #[test]
    fn a_task_is_what_every_reader_takes() {
        assert_eq!(
            task_text("  tidy “the” notes ").unwrap(),
            "tidy “the” notes"
        );
        assert_eq!(task_text(&"é".repeat(400)).unwrap().chars().count(), 400);
        for (words, why) in [
            ("", "task_unreadable"),
            (" \u{200d} ", "task_unreadable"),
            ("a\u{202e}b", "task_unreadable"),
            ("a\nb", "task_unreadable"),
        ] {
            assert_eq!(task_text(words).unwrap_err().code, why, "{words:?}");
        }
        assert_eq!(
            task_text(&"a".repeat(401)).unwrap_err().code,
            "task_too_long"
        );
    }
}
