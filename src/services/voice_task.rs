//! A spoken task for an agent, and the gate in front of it (ADR-2262, decision 11).
//!
//! Asking makes a proposal, which starts nothing. It is sent only for a confirmation signed
//! with the asker's key over all that their card showed, once, within [`PROPOSAL_LIFE`], on
//! the same socket. What is signed is compared with the proposal, and the proposal is sent.
//! So whoever holds the socket alone sends nothing, and changes nothing without being found.
//!
//! What a confirmed task is sent to is behind [`TaskReceiver`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use nostr_bbs_core::event::{verify_event_strict, NostrEvent};
use nostr_bbs_core::{has_visible_text, is_refused_request_char};
use serde::Serialize;
use unicode_security::{confusable_detection::skeleton, MixedScript};
use uuid::Uuid;

use crate::utils::nip98::urls_match;

/// How long a proposal waits for its confirmation.
pub const PROPOSAL_LIFE: Duration = Duration::from_secs(60);
/// The event that confirms a task. In the range that relays do not store, and read here only:
/// it is no sign-in, no approval and nothing for a board, and none of those is one of these.
pub const KIND_TASK_CONFIRMATION: u64 = 27_262;
/// How far the clock of a confirmation may be off, as for a sign-in.
const CLOCK_SECS: u64 = 60;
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
    /// What [`name_warning`] says of the agent's name.
    pub warning: String,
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
    /// The task `id` if it is [`TaskStanding::Kept`] and could be sent again.
    fn kept(&self, asker: &str, id: &str) -> Option<(Task, Destination)>;
    /// Hand over again what is signed and was not accepted, the same events. Without a new
    /// confirmation (`confirmed`) only the taking back of a task goes out, never a task.
    async fn again(&self, asker: &str, id: &str, confirmed: bool) -> TaskStanding;
    /// Send nothing more of a task, and take back what it left on the board. One that never
    /// came here is told as never sent, and is refused if it comes after all.
    async fn give_up(&self, asker: &str, id: &str) -> TaskStanding;
    /// Whether this deployment passes tasks on at all.
    fn is_set_up(&self) -> bool {
        true
    }
}

/// The id of a new proposal, which says when it was made ([`made_at`]).
pub fn proposal_id() -> String {
    Uuid::now_v7().to_string()
}

/// When the proposal `id` was made, in milliseconds since 1970.
pub fn made_at(id: &str) -> Option<u64> {
    let (secs, nanos) = Uuid::parse_str(id).ok()?.get_timestamp()?.to_unix();
    Some(secs * 1000 + u64::from(nanos) / 1_000_000)
}

/// What the wearer should know of the agent's `name`, or nothing: that it could be taken for
/// another one on the `roster` (names and keys), or is written in more than one script.
pub fn name_warning<'a>(
    name: &str,
    key: &str,
    roster: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
) -> String {
    let look = |name: &str| skeleton(name.trim()).collect::<String>();
    let (seen, small) = (look(name), look(&name.to_lowercase()));
    let alike = roster.into_iter().any(|(other, its_key)| {
        !its_key.is_some_and(|k| k.eq_ignore_ascii_case(key))
            && (look(other) == seen || look(&other.to_lowercase()) == small)
    });
    [
        (alike, "Another agent here has a name that looks the same."),
        (
            !name.is_single_script(),
            "This agent's name mixes letters of different scripts.",
        ),
    ]
    .iter()
    .filter_map(|(so, said)| so.then_some(*said))
    .collect::<Vec<_>>()
    .join(" ")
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

/// What is shown to the asker and waits for their confirmation.
pub struct Proposal {
    pub task: Task,
    pub to: Destination,
    /// The number under which the asker chose the agent.
    pub node: u32,
    /// The kept task that this one is, if it is to be sent again.
    pub again: Option<String>,
}

impl Proposal {
    /// The tags of a confirmation after the first, which names the server.
    fn tags(&self) -> [[String; 2]; 7] {
        [
            ("proposal", &self.task.id),
            ("node", &self.node.to_string()),
            ("agent", &self.task.agent),
            ("agent-name", &self.task.agent_name),
            ("text", &self.task.text),
            ("board", &self.to.board),
            ("column", &self.to.column),
        ]
        .map(|(name, value)| [name.to_string(), value.clone()])
    }

    /// Whether `signed` is this proposal's confirmation by its asker, for the server they
    /// reached at `server`. `unix` is the time.
    fn is_confirmed_by(&self, signed: &NostrEvent, server: &str, unix: u64) -> bool {
        signed.kind == KIND_TASK_CONFIRMATION
            && signed.pubkey == self.task.asker
            && signed.created_at.abs_diff(unix) <= CLOCK_SECS
            && signed.content.is_empty()
            && signed.tags.split_first().is_some_and(|(first, rest)| {
                matches!(&first[..], [u, at] if u == "u" && urls_match(server, at))
                    && rest == self.tags()
            })
            && verify_event_strict(signed).is_ok()
    }
}

/// The one open proposal of a socket.
#[derive(Default)]
pub struct Gate {
    open: Option<(Proposal, Instant)>,
}

impl Gate {
    /// Another proposal takes the place of the one before.
    pub fn propose(&mut self, proposal: Proposal, now: Instant) {
        self.open = Some((proposal, now));
    }

    /// The proposal `id`, taken out before anything is done with it, so that it is sent
    /// once at most. `asker` is who is signed in now, `server` the address they reached.
    pub fn confirm(
        &mut self,
        id: &str,
        asker: &str,
        signed: &NostrEvent,
        server: &str,
        (now, unix): (Instant, u64),
    ) -> Result<Proposal, NotSent> {
        let Some((open, since)) = self.open.take_if(|(open, _)| open.task.id == id) else {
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
        if now.duration_since(since) >= PROPOSAL_LIFE {
            return Err(NotSent::new(
                "proposal_expired",
                "That took too long, so nothing was sent. Ask again.",
            ));
        }
        if !open.is_confirmed_by(signed, server, unix) {
            return Err(NotSent::new(
                "not_confirmed",
                "What was confirmed is not what was asked for, so nothing was sent. Ask again.",
            ));
        }
        Ok(open)
    }

    /// Whether `id` was open. It is not any more.
    pub fn withdraw(&mut self, id: &str) -> bool {
        self.open.take_if(|(open, _)| open.task.id == id).is_some()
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

    fn kept(&self, _: &str, _: &str) -> Option<(Task, Destination)> {
        None
    }

    async fn again(&self, _: &str, _: &str, _: bool) -> TaskStanding {
        TaskStanding::NotSent(no_receiver())
    }

    async fn give_up(&self, _: &str, _: &str) -> TaskStanding {
        TaskStanding::NotSent(no_receiver())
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
    use nostr_sdk::prelude::{EventBuilder, JsonUtil, Keys, Kind, Tag, Timestamp};

    fn task(id: &str) -> Task {
        Task {
            id: id.into(),
            asker: "a".into(),
            agent: "b".into(),
            agent_name: "Mira".into(),
            text: "tidy the garden notes".into(),
            warning: String::new(),
        }
    }

    fn to() -> Destination {
        Destination {
            board: "Work".into(),
            column: "Mira".into(),
            binding: vec![],
        }
    }

    const HERE: &str = "http://server.home:3001/ws/speech";

    fn code(r: Result<Proposal, NotSent>) -> &'static str {
        r.err().expect("refused").code
    }

    /// The asker's own event for `made`, with `change` made to its kind, content and tags.
    fn signed(
        keys: &Keys,
        made: &Proposal,
        at: u64,
        change: impl Fn(&mut u16, &mut String, &mut Vec<Vec<String>>),
    ) -> NostrEvent {
        let mut tags = vec![vec!["u".to_string(), HERE.to_string()]];
        tags.extend(made.tags().map(Vec::from));
        let (mut kind, mut content) = (KIND_TASK_CONFIRMATION as u16, String::new());
        change(&mut kind, &mut content, &mut tags);
        let event = EventBuilder::new(Kind::Custom(kind), content)
            .tags(tags.into_iter().map(|t| Tag::parse(t).unwrap()))
            .custom_created_at(Timestamp::from(at))
            .sign_with_keys(keys)
            .unwrap();
        serde_json::from_str(&event.as_json()).unwrap()
    }

    fn proposal(keys: &Keys, id: &str) -> Proposal {
        let mut task = task(id);
        task.asker = keys.public_key().to_hex();
        Proposal {
            task,
            to: to(),
            node: 9,
            again: None,
        }
    }

    struct Asked {
        keys: Keys,
        gate: Gate,
        now: Instant,
    }

    const UNIX: u64 = 1_800_000_000;

    impl Asked {
        fn new() -> Self {
            Self {
                keys: Keys::generate(),
                gate: Gate::default(),
                now: Instant::now(),
            }
        }

        fn propose(&mut self, id: &str) {
            self.gate.propose(proposal(&self.keys, id), self.now);
        }

        /// Confirm `id` as a headset does, `later` than it was proposed.
        fn confirm(&mut self, id: &str, later: Duration) -> Result<Proposal, NotSent> {
            let signed = signed(&self.keys, &proposal(&self.keys, id), UNIX, |_, _, _| {});
            self.with(id, &signed, later)
        }

        fn with(
            &mut self,
            id: &str,
            signed: &NostrEvent,
            later: Duration,
        ) -> Result<Proposal, NotSent> {
            let asker = self.keys.public_key().to_hex();
            let at = (self.now + later, UNIX);
            self.gate.confirm(id, &asker, signed, HERE, at)
        }
    }

    const AT_ONCE: Duration = Duration::ZERO;

    #[test]
    fn a_proposal_is_confirmed_once_by_its_id() {
        let mut a = Asked::new();
        assert_eq!(code(a.confirm("1", AT_ONCE)), "proposal_unknown");
        a.propose("1");
        assert_eq!(code(a.confirm("2", AT_ONCE)), "proposal_unknown");
        // A wrong id has not used it up.
        let sent = a.confirm("1", AT_ONCE).ok().unwrap();
        assert!(sent.task == proposal(&a.keys, "1").task);
        assert_eq!(code(a.confirm("1", AT_ONCE)), "proposal_unknown");
    }

    #[test]
    fn it_ends_with_its_time_another_proposal_and_withdrawal() {
        let mut a = Asked::new();
        a.propose("1");
        assert_eq!(code(a.confirm("1", PROPOSAL_LIFE)), "proposal_expired");
        assert_eq!(code(a.confirm("1", AT_ONCE)), "proposal_unknown");
        a.propose("2");
        a.propose("3");
        assert_eq!(code(a.confirm("2", AT_ONCE)), "proposal_unknown");
        assert!(!a.gate.withdraw("2"));
        assert!(a.gate.withdraw("3"));
        assert_eq!(code(a.confirm("3", AT_ONCE)), "proposal_unknown");
    }

    #[test]
    fn another_user_neither_sends_it_nor_leaves_it_open() {
        let mut a = Asked::new();
        a.propose("1");
        let good = signed(&a.keys, &proposal(&a.keys, "1"), UNIX, |_, _, _| {});
        let at = (a.now, UNIX);
        let theirs = a.gate.confirm("1", "x", &good, HERE, at);
        assert_eq!(code(theirs), "proposal_of_another");
        assert_eq!(code(a.confirm("1", AT_ONCE)), "proposal_unknown");
    }

    /// Whoever holds the socket can change what goes either way. What the wearer saw is in
    /// what they signed.
    #[test]
    fn a_confirmation_of_anything_else_sends_nothing() {
        type Change = fn(&mut u16, &mut String, &mut Vec<Vec<String>>);
        let set = |name: &'static str, value: &'static str| {
            move |_: &mut u16, _: &mut String, tags: &mut Vec<Vec<String>>| {
                tags.iter_mut().find(|t| t[0] == name).unwrap()[1] = value.into();
            }
        };
        let mut a = Asked::new();
        let made = proposal(&a.keys, "1");
        let mut bad = vec![
            signed(&a.keys, &made, UNIX, set("text", "delete the garden notes")),
            signed(&a.keys, &made, UNIX, set("agent-name", "Nemo")),
            signed(&a.keys, &made, UNIX, set("agent", "c")),
            signed(&a.keys, &made, UNIX, set("node", "10")),
            signed(&a.keys, &made, UNIX, set("board", "Home")),
            signed(&a.keys, &made, UNIX, set("column", "Nemo")),
            signed(&a.keys, &made, UNIX, set("proposal", "2")),
            signed(
                &a.keys,
                &made,
                UNIX,
                set("u", "http://elsewhere:3001/ws/speech"),
            ),
            signed(&a.keys, &made, UNIX - 61, |_, _, _| {}),
            signed(&a.keys, &made, UNIX + 61, |_, _, _| {}),
            // Signed by somebody else, and what the same key signs elsewhere.
            signed(&Keys::generate(), &made, UNIX, |_, _, _| {}),
        ];
        let others: [Change; 6] = [
            |kind, _, _| *kind = 27_235,
            |kind, _, _| *kind = 31_403,
            |_, content, _| *content = "and more".into(),
            |_, _, tags| tags.push(vec!["text".into(), "more".into()]),
            |_, _, tags| tags.truncate(7),
            |_, _, tags| tags[4].push("more".into()),
        ];
        bad.extend(others.map(|change| signed(&a.keys, &made, UNIX, change)));
        // Changed after it was signed.
        let mut forged = bad[0].clone();
        forged.tags = signed(&a.keys, &made, UNIX, |_, _, _| {}).tags;
        bad.push(forged);
        for (n, event) in bad.iter().enumerate() {
            a.propose("1");
            assert_eq!(code(a.with("1", event, AT_ONCE)), "not_confirmed", "{n}");
            // It is gone with the first try.
            assert_eq!(code(a.confirm("1", AT_ONCE)), "proposal_unknown", "{n}");
        }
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

    #[test]
    fn a_name_that_could_be_taken_for_another_is_marked() {
        let roster = [
            ("Mira", Some("AA")),
            ("Nemo", None),
            ("Nell", Some("ee")),
            ("Мира", Some("cc")),
        ];
        let warning = |name: &str, key: &str| name_warning(name, key, roster);
        // The agent itself, as another of its rows may have it.
        for (name, key) in [
            ("Mira", "aa"),
            ("Ada", "dd"),
            ("Мира", "cc"),
            ("Ada 2.0", "dd"),
        ] {
            assert_eq!(warning(name, key), "", "{name}");
        }
        // The same name, capitals, a capital I for an L, and a name without a key.
        for name in ["Mira", " MIRA", "NeIl", "nemo"] {
            assert!(warning(name, "bb").contains("looks the same"), "{name}");
        }
        let both = warning("M\u{456}ra", "bb");
        assert!(both.contains("looks the same") && both.contains("different scripts"));
        assert!(!warning("Ad\u{430}", "bb").contains("looks the same"));
        assert!(warning("Ad\u{430}", "bb").contains("different scripts"));
    }

    #[test]
    fn a_proposals_id_says_when_it_was_made() {
        let now = || chrono::Utc::now().timestamp_millis().unsigned_abs();
        let before = now();
        let made = made_at(&proposal_id()).unwrap();
        assert!((before..=now()).contains(&made));
        assert_eq!(made_at("one"), None);
        assert_eq!(made_at(&Uuid::new_v4().to_string()), None);
    }
}
