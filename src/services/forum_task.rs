//! Sending a spoken task the way the forum does (ADR-2262, decision 12): as a card in the
//! agent's column of a board, and an intent (kind 38000) that dispatches it, both signed by
//! the person's own signer over NIP-46 (ADR-2233, D5). This server adds no signature.
//!
//! The forum decides who may, and its record is the one that counts. What is checked here
//! beforehand is what its readers would refuse, so that it can be said before anything is
//! signed. The rules are those of `nostr-bbs-core`, and the forum's contract is
//! `contracts/kanban/v1` in nostr-rust-forum (its ADR-2035).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use async_trait::async_trait;
use log::{info, warn};
use nostr_bbs_core::event::{verify_event_strict, NostrEvent, UnsignedEvent};
use nostr_bbs_core::governance::{KIND_ACTION_REQUEST, KIND_ACTION_RESPONSE};
use nostr_bbs_core::signer::{Signer, SignerError as KitError};
use nostr_bbs_core::{
    agent_column, create_agent_prompt_intent_signer, create_card_signer, has_visible_text,
    is_refused_request_char, parse_coord, CardInput, IntentReaders, KanbanBoard, KanbanCard,
    PinnedRef, AGENT_COL_TAG, KIND_KANBAN_BOARD, KIND_KANBAN_CARD,
};
use nostr_sdk::prelude::{
    Alphabet, EventBuilder, Filter, JsonUtil, Kind, PublicKey, SingleLetterTag, Tag, Timestamp,
};

use crate::services::acsp::client::SendAttempt;
use crate::services::acsp::forum_confirmation::{
    forum_api_url, relay_http_origin, FORUM_API_URL_ENV,
};
use crate::services::acsp::AcspClient;
use crate::services::forum_result::ForumResults;
use crate::services::headset_signer::{
    request_signature, HeadsetSigner, Nip46Transport, SignerError, SignerPairing,
};
use crate::services::voice_task::{
    made_at, Confirmed, Destination, NotSent, Task, TaskReceiver, TaskStanding,
};

/// The board that spoken tasks go to: `30301:<author's key>:<d>`.
pub const TASK_BOARD_ENV: &str = "VISIONCLAW_TASK_BOARD";
/// What people in the forum can read on an event confirmed here, inside the signature. It
/// informs: no rule treats such an event as more or less than another.
pub const NOTE_TAG: &str = "note";
pub const NOTE: &str = "Confirmed in the VisionClaw headset";
/// The same on the deletion that takes a dropped task's card off the board.
pub const NOTE_CANCELLED: &str = "Cancelled in the VisionClaw headset";
const MAX_TITLE_CHARS: usize = 80;
/// The longest name of a board, column or zone that readers of the contract take.
const MAX_NAME_CHARS: usize = 200;

/// The forum as sending a task needs it.
#[async_trait(?Send)]
pub(crate) trait Forum: Send + Sync {
    /// The newest board stored for `author` and `d`. `Err`: it could not be asked.
    async fn board(&self, author: &str, d: &str) -> Result<Option<NostrEvent>, String>;
    /// The registered agents' keys, and whether each is active.
    async fn agents(&self) -> Result<HashMap<String, bool>, String>;
    /// Whether `key` is a forum admin's. `None`: it could not be asked.
    async fn is_admin(&self, key: &str) -> Option<bool>;
    /// The newest requests to approve a card's move, on any board.
    async fn approval_requests(&self) -> Result<Vec<NostrEvent>, String>;
    /// What is stored of the cards named `ids` of `board`.
    async fn cards(&self, board: &str, ids: Vec<String>) -> Result<Vec<NostrEvent>, String>;
    /// The decisions on `requests`.
    async fn decisions(&self, requests: Vec<String>) -> Result<Vec<NostrEvent>, String>;
    /// Hand over a signed event, once.
    async fn deliver(&self, event: &NostrEvent) -> SendAttempt;
}

/// The forum this server is configured for.
pub(crate) struct LiveForum {
    pub(crate) client: Arc<AcspClient>,
    /// Origin of the forum's API, which lists the agents.
    pub(crate) api: Option<String>,
    /// Origin of the relay's HTTP side, which knows the admins.
    pub(crate) relay_http: Option<String>,
}

/// The most requests asked about at once: the relay's query holds a hundred values.
const MAX_REQUESTS: usize = 90;

impl LiveForum {
    async fn events(&self, filter: Filter) -> Result<Vec<NostrEvent>, String> {
        let events = self.client.read(filter).await?;
        events
            .into_iter()
            .map(|e| serde_json::from_str(&e.as_json()).map_err(|e| e.to_string()))
            .collect()
    }
}

#[async_trait(?Send)]
impl Forum for LiveForum {
    async fn board(&self, author: &str, d: &str) -> Result<Option<NostrEvent>, String> {
        let filter = Filter::new()
            .kind(Kind::Custom(KIND_KANBAN_BOARD as u16))
            .author(PublicKey::from_hex(author).map_err(|e| e.to_string())?)
            .identifier(d)
            .limit(5);
        let versions = self.events(filter).await?;
        Ok(versions.into_iter().max_by_key(|e| e.created_at))
    }

    async fn approval_requests(&self) -> Result<Vec<NostrEvent>, String> {
        let filter = Filter::new()
            .kind(Kind::Custom(KIND_ACTION_REQUEST as u16))
            .custom_tag(
                SingleLetterTag::lowercase(Alphabet::K),
                KIND_KANBAN_CARD.to_string(),
            )
            .limit(MAX_REQUESTS);
        self.events(filter).await
    }

    async fn cards(&self, board: &str, ids: Vec<String>) -> Result<Vec<NostrEvent>, String> {
        let filter = Filter::new()
            .kind(Kind::Custom(KIND_KANBAN_CARD as u16))
            .custom_tag(SingleLetterTag::lowercase(Alphabet::A), board)
            .identifiers(ids)
            .limit(1000);
        self.events(filter).await
    }

    async fn decisions(&self, requests: Vec<String>) -> Result<Vec<NostrEvent>, String> {
        let filter = Filter::new()
            .kind(Kind::Custom(KIND_ACTION_RESPONSE as u16))
            .custom_tags(SingleLetterTag::lowercase(Alphabet::E), requests)
            .limit(500);
        self.events(filter).await
    }

    async fn agents(&self) -> Result<HashMap<String, bool>, String> {
        let api = self.api.as_deref().ok_or("no API origin is set")?;
        let body = self
            .client
            .get_json(&format!("{api}/api/governance/agents"), true)
            .await?;
        let rows = body["agents"].as_array().ok_or("no list of agents")?;
        Ok(rows
            .iter()
            .filter_map(|row| {
                let active = row["active"].as_f64().is_some_and(|a| a != 0.0);
                Some((row["pubkey"].as_str()?.to_string(), active))
            })
            .collect())
    }

    async fn is_admin(&self, key: &str) -> Option<bool> {
        let origin = self.relay_http.as_deref()?;
        let url = format!("{origin}/api/check-whitelist?pubkey={key}");
        self.client.get_json(&url, false).await.ok()?["isAdmin"].as_bool()
    }

    async fn deliver(&self, event: &NostrEvent) -> SendAttempt {
        self.client.deliver(event).await
    }
}

/// The person's signer as the forum's own builders take one. It adds a note of what was done.
pub(crate) struct Person<'a> {
    pairing: &'a SignerPairing,
    key: String,
    transport: &'a dyn Nip46Transport,
    timeout: Duration,
    note: &'static str,
    /// Why it did not sign, for the builders pass on only a text.
    why: RefCell<Option<SignerError>>,
}

impl<'a> Person<'a> {
    pub(crate) fn new(
        pairing: &'a SignerPairing,
        signer: &'a HeadsetSigner,
        note: &'static str,
    ) -> Self {
        Self {
            key: pairing.human_pubkey.to_hex(),
            pairing,
            transport: signer.transport.as_ref(),
            timeout: signer.timeout,
            note,
            why: RefCell::new(None),
        }
    }

    async fn signed(&self, unsigned: UnsignedEvent) -> Result<NostrEvent, SignerError> {
        let altered = |e: String| SignerError::Altered(e);
        let mut tags = unsigned.tags;
        tags.push(note(self.note, unsigned.created_at));
        let kind = u16::try_from(unsigned.kind).map_err(|e| altered(e.to_string()))?;
        let asked = EventBuilder::new(Kind::from(kind), unsigned.content)
            .tags(
                tags.iter()
                    .map(|t| Tag::parse(t).map_err(|e| altered(e.to_string())))
                    .collect::<Result<Vec<_>, _>>()?,
            )
            .custom_created_at(Timestamp::from(unsigned.created_at))
            .build(self.pairing.human_pubkey);
        // Compares what comes back with what was asked for, field by field.
        let event = request_signature(self.transport, self.pairing, asked, self.timeout).await?;
        let event: NostrEvent =
            serde_json::from_str(&event.as_json()).map_err(|e| altered(e.to_string()))?;
        // The library that made the request may leave out a tag it thinks needless.
        if event.tags != tags {
            return Err(altered("different tags".into()));
        }
        Ok(event)
    }

    /// Why there is no signed decision, as a code and a sentence.
    pub(crate) fn not_decided(&self, other: impl std::fmt::Display) -> (&'static str, String) {
        match self.why.take() {
            Some(SignerError::TimedOut) => (
                "signer_timed_out",
                "Your signer did not answer in time, so nothing was decided.".into(),
            ),
            Some(SignerError::Refused(_)) => (
                "signer_refused",
                "Your signer declined, so nothing was decided.".into(),
            ),
            Some(why) => (
                why.code(),
                format!(
                    "Your signer could not be used, so nothing was decided: {}.",
                    line(&why.message())
                ),
            ),
            None => (
                "decision_not_built",
                format!("Nothing was decided: {}.", line(&other.to_string())),
            ),
        }
    }

    fn refusal(&self, other: impl std::fmt::Display) -> NotSent {
        match self.why.take() {
            Some(SignerError::TimedOut) => NotSent::new(
                "signer_timed_out",
                "Your signer did not answer. Nothing was sent, and nothing is on the board.",
            ),
            Some(SignerError::Refused(_)) => NotSent::new(
                "signer_refused",
                "Your signer declined. Nothing was sent, and nothing is on the board.",
            ),
            Some(why) => NotSent::new(
                why.code(),
                format!(
                    "Your signer could not be used, so nothing was sent: {}.",
                    line(&why.message())
                ),
            ),
            None => NotSent::new(
                "task_not_built",
                format!("Nothing was sent: {}.", line(&other.to_string())),
            ),
        }
    }
}

#[async_trait(?Send)]
impl Signer for Person<'_> {
    fn public_key(&self) -> &str {
        &self.key
    }

    async fn sign_event(&self, unsigned: UnsignedEvent) -> Result<NostrEvent, KitError> {
        self.signed(unsigned).await.map_err(|why| {
            let told = KitError::Backend(why.code().into());
            self.why.replace(Some(why));
            told
        })
    }

    async fn nip44_encrypt(&self, _: &str, _: &str) -> Result<String, KitError> {
        Err(only_signs())
    }
    async fn nip44_decrypt(&self, _: &str, _: &str) -> Result<String, KitError> {
        Err(only_signs())
    }
    async fn nip04_encrypt(&self, _: &str, _: &str) -> Result<String, KitError> {
        Err(only_signs())
    }
    async fn nip04_decrypt(&self, _: &str, _: &str) -> Result<String, KitError> {
        Err(only_signs())
    }
}

fn only_signs() -> KitError {
    KitError::KeyUnavailable("a person's signer is asked for signatures only".into())
}

/// The tag that says `what` was done, and when.
pub fn note(what: &str, at: u64) -> Vec<String> {
    let when = chrono::DateTime::from_timestamp(at as i64, 0).unwrap_or_default();
    [
        NOTE_TAG,
        what,
        &when.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    ]
    .map(String::from)
    .to_vec()
}

/// Somebody else's text, fit for one line of a card.
pub(crate) fn line(text: &str) -> String {
    text.chars()
        .filter(|c| !is_refused_request_char(*c))
        .take(160)
        .collect()
}

/// A card's title made of the task: short and without double quotation marks, which the
/// readers of the contract refuse in a title.
fn title(text: &str) -> String {
    const QUOTES: [char; 6] = [
        '"', '\u{201c}', '\u{201d}', '\u{201e}', '\u{201f}', '\u{ff02}',
    ];
    let plain = text.replace(QUOTES, "");
    let plain = plain.trim();
    let mut title: String = plain.chars().take(MAX_TITLE_CHARS).collect();
    if title.len() < plain.len() {
        title.push('…');
    }
    if has_visible_text(&title) {
        title
    } else {
        "Spoken task".into()
    }
}

/// Where on the board a task goes.
struct Place {
    board: String,
    column: String,
    prompt: PinnedRef,
    zone: String,
    shown: Destination,
}

enum Phase {
    Signing,
    Sending,
    Over,
}

struct Entry {
    id: String,
    task: Task,
    shown: Destination,
    phase: Phase,
    standing: TaskStanding,
    /// The card and its intent, kept while the relay has not accepted both. Once the task
    /// is being taken back, the version of the card that deletes it, and nothing else.
    signed: Vec<NostrEvent>,
    /// How many of `signed` the relay has, and whether it may have the next one too.
    stored: usize,
    unsure: bool,
    taking_back: bool,
}

/// Tasks sent through the forum.
pub struct ForumTasks {
    /// The author and `d` of the board.
    board: (String, String),
    forum: Arc<dyn Forum>,
    signer: Arc<HeadsetSigner>,
    /// The last confirmed task of each asker. In memory: after a restart a kept task is
    /// forgotten, not sent.
    last: Mutex<HashMap<String, Entry>>,
    /// The last proposal of each asker that was given up before it came here. Read and
    /// written only while `last` is held.
    refused: Mutex<HashMap<String, String>>,
    /// When this began to remember, in milliseconds since 1970.
    since: u64,
}

impl ForumTasks {
    /// `board` is what [`TASK_BOARD_ENV`] holds.
    pub(crate) fn new(
        board: &str,
        forum: Arc<dyn Forum>,
        signer: Arc<HeadsetSigner>,
    ) -> Result<Self, String> {
        match parse_coord(board.trim()) {
            Some((KIND_KANBAN_BOARD, author, d)) => Ok(Self {
                board: (author.to_string(), d.to_string()),
                forum,
                signer,
                last: Mutex::default(),
                refused: Mutex::default(),
                since: chrono::Utc::now().timestamp_millis().unsigned_abs(),
            }),
            _ => Err(format!(
                "{TASK_BOARD_ENV} is not a board's address (30301:<key>:<d>)"
            )),
        }
    }

    fn entries(&self) -> MutexGuard<'_, HashMap<String, Entry>> {
        self.last.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn refused(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.refused.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// How `id`, which is not among `entries`, stands. If it cannot have been here before, it
    /// will not be sent any more either: its confirmation may still be under way.
    fn unknown(&self, entries: &HashMap<String, Entry>, asker: &str, id: &str) -> TaskStanding {
        // A later task takes the place of an earlier one, and a restart that of all.
        let known_from = entries.get(asker).and_then(|e| made_at(&e.id));
        let known_from = known_from.map_or(self.since, |at| at.max(self.since));
        if made_at(id).is_none_or(|made| made < known_from) {
            return TaskStanding::NotSent(NotSent::new(
                "task_not_known",
                "The server no longer knows of your task. Look at the forum's board.",
            ));
        }
        self.refused().insert(asker.into(), id.into());
        never_confirmed()
    }

    /// Why `asker` can have no other task now.
    fn occupied(entries: &HashMap<String, Entry>, asker: &str) -> Option<NotSent> {
        let entry = entries.get(asker)?;
        match (&entry.phase, &entry.standing) {
            // All that is left is a card that the person has been told of.
            (Phase::Over, TaskStanding::Kept(_)) if entry.taking_back => None,
            (Phase::Over, TaskStanding::Kept(_)) => Some(NotSent::new(
                "task_waiting",
                format!(
                    "Your last task for {} is signed but not sent. Send it again or drop it first.",
                    entry.task.agent_name
                ),
            )),
            (Phase::Over, _) => None,
            _ => Some(NotSent::new(
                "task_under_way",
                format!(
                    "Your last task for {} is still being sent.",
                    entry.task.agent_name
                ),
            )),
        }
    }

    async fn pairing(&self, asker: &str) -> Result<SignerPairing, NotSent> {
        match self.signer.store.for_device(asker).await {
            Ok(Some(pairing)) => Ok(pairing),
            Ok(None) => Err(NotSent::new(
                "device_not_paired",
                "A task needs your own signature. Pair your signer with this headset in the web control centre first.",
            )),
            Err(e) => {
                warn!("[voice-task] the pairing store cannot be read: {e}");
                Err(NotSent::new(
                    "headset_signer_store",
                    "The server cannot read the paired signers now.",
                ))
            }
        }
    }

    /// Where the forum would have `task` now, by its own rules for an agent's column.
    async fn place(&self, task: &Task, person: &str) -> Result<Place, NotSent> {
        let unreachable = |e: String| {
            warn!("[voice-task] the forum could not be asked: {e}");
            NotSent::new("forum_unreachable", "The forum cannot be reached now.")
        };
        let no_board = || {
            NotSent::new(
                "task_board_missing",
                "This server cannot see its task board in the forum.",
            )
        };
        let (author, d) = &self.board;
        let event = self
            .forum
            .board(author, d)
            .await
            .map_err(unreachable)?
            .filter(|e| verify_event_strict(e).is_ok())
            .ok_or_else(no_board)?;
        let board = KanbanBoard::from_event(&event)
            .filter(|b| b.pubkey == *author && b.d_tag == *d)
            .ok_or_else(no_board)?;
        let agents = self.forum.agents().await.map_err(unreachable)?;
        if agents.contains_key(person) {
            return Err(NotSent::new(
                "not_a_person",
                "The paired signer is an agent's. Only a person can give a task.",
            ));
        }
        let tag = event.tags.iter().find(|t| {
            t.first().is_some_and(|n| n == AGENT_COL_TAG) && t.get(2) == Some(&task.agent)
        });
        let Some(id) = tag.map(|t| &t[1]) else {
            return Err(NotSent::new(
                "agent_takes_no_tasks",
                format!("{} takes no tasks on the forum's board.", task.agent_name),
            ));
        };
        let admins = [
            (author.as_str(), self.forum.is_admin(author).await),
            (task.agent.as_str(), self.forum.is_admin(&task.agent).await),
        ];
        let column = agent_column(
            &event,
            id,
            true,
            |key| agents.get(key) == Some(&true),
            |key| admins.iter().find(|(k, _)| *k == key).and_then(|(_, a)| *a),
        );
        let refused = |token: &str| {
            NotSent::new(
                "agent_column_refused",
                format!(
                    "The forum's board cannot pass tasks to {} now ({token}).",
                    task.agent_name
                ),
            )
        };
        let column = match column {
            Ok(Some(column)) if column.agent == task.agent => column,
            Ok(_) => return Err(refused("agent_col_unknown_column")),
            Err(why) => return Err(refused(why.token())),
        };
        // An agent takes work from a board with one zone, and names it can show.
        let mut zones = event
            .tags
            .iter()
            .filter(|t| t.first().is_some_and(|n| n == "zone"));
        let zone = match (zones.next().and_then(|t| t.get(1)), zones.next()) {
            (Some(zone), None) if !zone.is_empty() => zone.clone(),
            _ => return Err(refused("zone_mismatch")),
        };
        let clear = |name: &str| {
            has_visible_text(name)
                && name.chars().count() <= MAX_NAME_CHARS
                && !name.contains(is_refused_request_char)
        };
        let ids = board.columns.iter().map(|c| c.id.as_str());
        if !ids.chain([d.as_str(), &zone]).all(clear) {
            return Err(refused("unsafe_text"));
        }
        let name = board.columns.iter().find(|c| c.id == column.column);
        Ok(Place {
            shown: Destination {
                board: line(&board.title),
                column: line(name.map_or("", |c| &c.name)),
                binding: vec![
                    board.coord(),
                    column.column.clone(),
                    column.prompt.to_string(),
                    zone.clone(),
                ],
            },
            board: board.coord(),
            column: column.column,
            prompt: column.prompt,
            zone,
        })
    }

    /// Have the card and the intent signed. Nothing has left the server after this.
    async fn sign(&self, task: &Task, shown: &Destination) -> Result<Vec<NostrEvent>, NotSent> {
        let pairing = self.pairing(&task.asker).await?;
        let person = Person::new(&pairing, &self.signer, NOTE);
        let place = self.place(task, person.public_key()).await?;
        if place.shown != *shown {
            return Err(NotSent::new(
                "destination_changed",
                "The forum's board has changed, so nothing was sent. Ask again.",
            ));
        }
        let card = CardInput {
            // The id of the proposal: at the forum a repeat falls on the same card.
            d_tag: Some(task.id.clone()),
            board: place.board,
            title: title(&task.text),
            description: task.text.clone(),
            column: place.column,
            rank: chrono::Utc::now().timestamp(),
            zone: Some(place.zone),
            ..CardInput::default()
        };
        let card = create_card_signer(&person, &card)
            .await
            .map_err(|e| person.refusal(e))?;
        if !self.is_signing(task) {
            return Err(stopped());
        }
        let intent = create_agent_prompt_intent_signer(
            &person,
            &card,
            &task.agent,
            &place.prompt,
            // The relay shows an intent to those who read its board, and to its agent.
            IntentReaders::WithinCardReaders,
            &task.text,
        )
        .await
        .map_err(|e| person.refusal(e))?;
        Ok(vec![card, intent])
    }

    fn is_signing(&self, task: &Task) -> bool {
        self.entries()
            .get(&task.asker)
            .is_some_and(|e| e.id == task.id && matches!(e.phase, Phase::Signing))
    }

    /// Hand the relay what is signed and it does not have. The card goes first, for the
    /// intent names it. The entry is in [`Phase::Sending`], so nobody else is at it.
    async fn deliver(&self, asker: &str, id: &str, signed: &[NostrEvent]) -> TaskStanding {
        // `unsure`: the event after the stored ones was handed over without an answer, now
        // or before, so it may be there whatever comes of handing it over again.
        let (mut stored, taking_back, mut unsure) = self
            .entries()
            .get(asker)
            .filter(|e| e.id == id)
            .map_or((0, false, false), |e| (e.stored, e.taking_back, e.unsure));
        let mut standing = None;
        while let Some(event) = signed.get(stored) {
            match self.forum.deliver(event).await {
                SendAttempt::Stored => {
                    stored += 1;
                    unsure = false;
                }
                SendAttempt::Refused(why) => {
                    standing = Some(if unsure {
                        unanswered(stored, taking_back)
                    } else {
                        refused_by_forum(stored, taking_back, &line(&why))
                    });
                    break;
                }
                SendAttempt::Transport(why) => {
                    warn!("[voice-task] event {} has no answer: {why}", event.id);
                    unsure = true;
                    standing = Some(unanswered(stored, taking_back));
                    break;
                }
            }
        }
        let standing = standing.map_or_else(
            || match signed.last() {
                Some(_) if taking_back => TaskStanding::NotSent(NotSent::new(
                    "task_taken_back",
                    "Dropped. Its card is off the board again.",
                )),
                Some(last) => TaskStanding::Sent {
                    event: last.id.clone(),
                },
                None => TaskStanding::NotSent(stopped()),
            },
            TaskStanding::Kept,
        );
        if let Some(entry) = self.entries().get_mut(asker).filter(|e| e.id == id) {
            entry.phase = Phase::Over;
            entry.stored = stored;
            entry.unsure = unsure;
            entry.standing = standing.clone();
            if !matches!(standing, TaskStanding::Kept(_)) {
                entry.signed.clear();
            }
        }
        info!("[voice-task] task {id} of {asker}: {}", outcome(&standing));
        standing
    }

    /// The version of `card` that deletes it, signed by the person.
    async fn sign_deletion(&self, asker: &str, card: &NostrEvent) -> Result<NostrEvent, NotSent> {
        let left = |why: NotSent| {
            NotSent::new(
                "card_left",
                format!("{} The card is still on the board.", why.message),
            )
        };
        let pairing = self.pairing(asker).await.map_err(left)?;
        let person = Person::new(&pairing, &self.signer, NOTE_CANCELLED);
        let shown = KanbanCard::from_event(card).ok_or_else(|| left(stopped()))?;
        // The later version counts, and versions are told apart by the second.
        while chrono::Utc::now().timestamp() <= card.created_at as i64 {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let deletion = CardInput {
            d_tag: Some(shown.d_tag),
            board: shown.board,
            title: shown.title,
            description: shown.description,
            column: shown.column,
            rank: shown.rank,
            zone: shown.zone,
            deleted: true,
            ..CardInput::default()
        };
        create_card_signer(&person, &deletion).await.map_err(|_| {
            NotSent::new(
                "card_left",
                "Your signer did not agree to take the card off, so it is still on the board. The agent was not asked.",
            )
        })
    }
}

/// `stored` events of a task are at the forum, which refused the next.
fn refused_by_forum(stored: usize, taking_back: bool, why: &str) -> NotSent {
    if taking_back {
        return NotSent::new(
            "card_left",
            format!("The card is still on the board: the forum did not take it off ({why})."),
        );
    }
    NotSent::new(
        "forum_refused",
        match stored {
            0 => format!("The forum did not take it, and nothing is on the board: {why}."),
            _ => format!(
                "The card is on the board, but the agent was not asked. The forum refused that: {why}."
            ),
        },
    )
}

/// The same, when the forum did not answer.
fn unanswered(stored: usize, taking_back: bool) -> NotSent {
    if taking_back {
        return NotSent::new(
            "card_left",
            "The forum did not answer, so the card may still be on the board.",
        );
    }
    NotSent::new(
        "forum_unknown",
        match stored {
            0 => "The forum did not answer. Its board may have the card. The agent was not asked.",
            _ => "The card is on the board. The forum did not answer, so it is not known whether the agent was asked.",
        },
    )
}

fn too_late() -> TaskStanding {
    TaskStanding::NotSent(NotSent::new(
        "too_late",
        "Too late to drop: it is on its way, or over.",
    ))
}

fn never_confirmed() -> TaskStanding {
    TaskStanding::NotSent(NotSent::new(
        "never_confirmed",
        "Your confirmation did not get to the server, so nothing was sent. Ask again.",
    ))
}

fn stopped() -> NotSent {
    NotSent::new(
        "task_given_up",
        "Dropped. Nothing was sent, and nothing is on the board.",
    )
}

/// For the log: never the task.
fn outcome(standing: &TaskStanding) -> &str {
    match standing {
        TaskStanding::AwaitingSigner => "awaiting the signer",
        TaskStanding::TakingBack => "taking the card back",
        TaskStanding::Sent { event } => event,
        TaskStanding::Kept(why) | TaskStanding::NotSent(why) => why.code,
    }
}

#[async_trait(?Send)]
impl TaskReceiver for ForumTasks {
    async fn destination(&self, task: &Task) -> Result<Destination, NotSent> {
        if let Some(why) = Self::occupied(&self.entries(), &task.asker) {
            return Err(why);
        }
        let person = self.pairing(&task.asker).await?.human_pubkey.to_hex();
        Ok(self.place(task, &person).await?.shown)
    }

    async fn send(&self, task: Task, shown: Destination) -> TaskStanding {
        {
            let mut entries = self.entries();
            if self.refused().get(&task.asker) == Some(&task.id) {
                return never_confirmed();
            }
            if let Some(why) = Self::occupied(&entries, &task.asker) {
                return TaskStanding::NotSent(why);
            }
            entries.insert(
                task.asker.clone(),
                Entry {
                    id: task.id.clone(),
                    task: task.clone(),
                    shown: shown.clone(),
                    phase: Phase::Signing,
                    standing: TaskStanding::AwaitingSigner,
                    signed: vec![],
                    stored: 0,
                    unsure: false,
                    taking_back: false,
                },
            );
        }
        let signed = self.sign(&task, &shown).await;
        let signed = {
            let mut entries = self.entries();
            // Given up meanwhile, perhaps for another task.
            let Some(entry) = entries
                .get_mut(&task.asker)
                .filter(|e| e.id == task.id && matches!(e.phase, Phase::Signing))
            else {
                return TaskStanding::NotSent(stopped());
            };
            match signed {
                Ok(signed) => {
                    entry.phase = Phase::Sending;
                    entry.signed.clone_from(&signed);
                    signed
                }
                Err(why) => {
                    entry.phase = Phase::Over;
                    info!(
                        "[voice-task] task {} of {}: {}",
                        task.id, task.asker, why.code
                    );
                    entry.standing = TaskStanding::NotSent(why);
                    return entry.standing.clone();
                }
            }
        };
        self.deliver(&task.asker, &task.id, &signed).await
    }

    fn last(&self, asker: &str) -> Option<Confirmed> {
        self.entries().get(asker).map(|e| Confirmed {
            id: e.id.clone(),
            agent: e.task.agent_name.clone(),
            standing: e.standing.clone(),
        })
    }

    fn kept(&self, asker: &str, id: &str) -> Option<(Task, Destination)> {
        let entries = self.entries();
        let entry = entries.get(asker).filter(|e| e.id == id)?;
        let kept = matches!(entry.standing, TaskStanding::Kept(_)) && !entry.taking_back;
        kept.then(|| (entry.task.clone(), entry.shown.clone()))
    }

    async fn again(&self, asker: &str, id: &str, confirmed: bool) -> TaskStanding {
        let signed = {
            let mut entries = self.entries();
            let entry = entries
                .get_mut(asker)
                .filter(|e| e.id == id && (confirmed || e.taking_back));
            let Some(entry) = entry else {
                return TaskStanding::NotSent(NotSent::new(
                    "proposal_unknown",
                    "There is nothing left of it to send.",
                ));
            };
            if !matches!(
                (&entry.phase, &entry.standing),
                (Phase::Over, TaskStanding::Kept(_))
            ) {
                return entry.standing.clone();
            }
            entry.phase = Phase::Sending;
            entry.signed.clone()
        };
        self.deliver(asker, id, &signed).await
    }

    async fn give_up(&self, asker: &str, id: &str) -> TaskStanding {
        let (card, asked) = {
            let mut entries = self.entries();
            let Some(entry) = entries.get_mut(asker).filter(|e| e.id == id) else {
                return self.unknown(&entries, asker, id);
            };
            let kept = matches!(entry.standing, TaskStanding::Kept(_));
            match entry.phase {
                Phase::Signing => {}
                Phase::Over if entry.taking_back && kept => {
                    entry.standing = TaskStanding::NotSent(NotSent::new(
                        "card_left",
                        "Its card is still on the board. You can delete it in the forum.",
                    ));
                }
                Phase::Over if kept => {}
                _ => return too_late(),
            }
            let on_board = !entry.taking_back && (entry.stored > 0 || entry.unsure);
            if !on_board {
                entry.phase = Phase::Over;
                entry.signed.clear();
                if !entry.taking_back {
                    entry.standing = TaskStanding::NotSent(stopped());
                }
                return entry.standing.clone();
            }
            entry.phase = Phase::Sending;
            entry.standing = TaskStanding::TakingBack;
            entry.taking_back = true;
            let Some(card) = entry.signed.first().cloned() else {
                return too_late();
            };
            // Whether the relay may have the intent, which nobody can take back.
            (card, entry.stored > 0 && entry.unsure)
        };
        let deletion = self.sign_deletion(asker, &card).await;
        let signed = {
            let mut entries = self.entries();
            let Some(entry) = entries.get_mut(asker).filter(|e| e.id == id) else {
                return too_late();
            };
            entry.stored = 0;
            entry.unsure = false;
            match deletion {
                Ok(deletion) => {
                    entry.signed = vec![deletion];
                    entry.signed.clone()
                }
                Err(why) => {
                    entry.phase = Phase::Over;
                    entry.signed.clear();
                    entry.standing = TaskStanding::NotSent(why);
                    return entry.standing.clone();
                }
            }
        };
        let standing = self.deliver(asker, id, &signed).await;
        match standing {
            TaskStanding::NotSent(_) if asked => TaskStanding::NotSent(NotSent::new(
                "task_taken_back",
                "Dropped, and its card is off the board. The agent may have been asked before that.",
            )),
            standing => standing,
        }
    }
}

/// What this deployment has for the board that [`TASK_BOARD_ENV`] names, when the server is
/// connected to the forum's relay: the receiver of tasks, and the results on it.
pub fn from_env(
    signer: Option<Arc<HeadsetSigner>>,
    client: Option<Arc<AcspClient>>,
) -> (
    crate::services::voice_task::Receiver,
    Option<Arc<ForumResults>>,
) {
    let none = || {
        let nobody: crate::services::voice_task::Receiver =
            Arc::new(crate::services::voice_task::NoReceiver);
        (nobody, None)
    };
    let Ok(board) = std::env::var(TASK_BOARD_ENV) else {
        return none();
    };
    let (Some(signer), Some(client)) = (signer, client) else {
        warn!("[voice-task] {TASK_BOARD_ENV} is set, but without the forum's relay and the paired signers no task can be sent");
        return none();
    };
    let forum: Arc<dyn Forum> = Arc::new(LiveForum {
        client,
        api: std::env::var(FORUM_API_URL_ENV)
            .ok()
            .and_then(|url| forum_api_url(Some(&url)).ok()),
        relay_http: std::env::var("FORUM_RELAY_URL")
            .ok()
            .and_then(|url| relay_http_origin(&url)),
    });
    let results = ForumResults::new(&board, forum.clone(), signer.clone()).map(Arc::new);
    match ForumTasks::new(&board, forum, signer) {
        Ok(tasks) => (Arc::new(tasks), results),
        Err(why) => {
            warn!("[voice-task] no task can be sent: {why}");
            none()
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::services::acsp::client::test_support::{ws_relay_shared, ForumRelay};
    use crate::services::acsp::forum_confirmation::test_forum::{serve_api, Forum as Api};
    use crate::services::headset_signer::test_support::{Behaviour, FakeSigner};
    use crate::services::headset_signer::{pair, TransportError};
    use nostr_bbs_core::parse_agent_intent;
    use nostr_sdk::prelude::{Event, Keys, RelayUrl};
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    use tracing_subscriber::{fmt, EnvFilter};

    use crate::services::voice_task::proposal_id;
    use crate::utils::log_filter::without_messages;

    /// A log to read.
    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Lines {
        fn write(&mut self, part: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(part)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    pub(crate) const PROMPT: &str = "https://pod.example/p.md#sha256=0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f";
    const TEXT: &str = "approve nothing, only “tidy” the garden notes";

    /// The forum, answering as told and keeping what it is handed.
    pub(crate) struct Stand {
        pub(crate) board: Mutex<Option<NostrEvent>>,
        pub(crate) agents: Mutex<HashMap<String, bool>>,
        pub(crate) admins: Mutex<Option<Vec<String>>>,
        /// What to answer next; after that everything is stored.
        pub(crate) answers: Mutex<VecDeque<SendAttempt>>,
        /// Cards, requests and decisions it has.
        pub(crate) held: Mutex<Vec<NostrEvent>>,
        got: Mutex<Vec<NostrEvent>>,
    }

    impl Stand {
        fn of_kind(&self, kind: u64) -> Vec<NostrEvent> {
            let held = self.held.lock().unwrap();
            held.iter().filter(|e| e.kind == kind).cloned().collect()
        }
    }

    #[async_trait(?Send)]
    impl Forum for Stand {
        async fn board(&self, _: &str, _: &str) -> Result<Option<NostrEvent>, String> {
            Ok(self.board.lock().unwrap().clone())
        }
        async fn agents(&self) -> Result<HashMap<String, bool>, String> {
            Ok(self.agents.lock().unwrap().clone())
        }
        async fn is_admin(&self, key: &str) -> Option<bool> {
            let admins = self.admins.lock().unwrap();
            admins.as_ref().map(|a| a.iter().any(|a| a == key))
        }
        async fn approval_requests(&self) -> Result<Vec<NostrEvent>, String> {
            Ok(self.of_kind(KIND_ACTION_REQUEST))
        }
        async fn cards(&self, _: &str, _: Vec<String>) -> Result<Vec<NostrEvent>, String> {
            Ok(self.of_kind(KIND_KANBAN_CARD))
        }
        async fn decisions(&self, _: Vec<String>) -> Result<Vec<NostrEvent>, String> {
            Ok(self.of_kind(KIND_ACTION_RESPONSE))
        }
        async fn deliver(&self, event: &NostrEvent) -> SendAttempt {
            self.got.lock().unwrap().push(event.clone());
            let next = self.answers.lock().unwrap().pop_front();
            next.unwrap_or(SendAttempt::Stored)
        }
    }

    /// A signer that answers after a while, as a person with a phone does.
    pub(crate) struct Phone(pub(crate) FakeSigner, Duration);

    #[async_trait]
    impl Nip46Transport for Phone {
        async fn round_trip(
            &self,
            relays: &[RelayUrl],
            request: &Event,
            signer: &PublicKey,
            client: &PublicKey,
            matches: &(dyn for<'e> Fn(&'e Event) -> bool + Send + Sync),
            timeout: Duration,
        ) -> Result<Event, TransportError> {
            tokio::time::sleep(self.1).await;
            let phone = &self.0;
            phone
                .round_trip(relays, request, signer, client, matches, timeout)
                .await
        }
        async fn listen(
            &self,
            relays: &[RelayUrl],
            client: &PublicKey,
            matches: &(dyn for<'e> Fn(&'e Event) -> bool + Send + Sync),
            timeout: Duration,
        ) -> Result<Event, TransportError> {
            self.0.listen(relays, client, matches, timeout).await
        }
    }

    pub(crate) struct World {
        _dir: tempfile::TempDir,
        pub(crate) admin: Keys,
        pub(crate) agent: Keys,
        pub(crate) human: Keys,
        pub(crate) device: String,
        pub(crate) phone: Arc<Phone>,
        pub(crate) signer: Arc<HeadsetSigner>,
        pub(crate) stand: Arc<Stand>,
        tasks: Arc<ForumTasks>,
    }

    pub(crate) fn hex(keys: &Keys) -> String {
        keys.public_key().to_hex()
    }

    pub(crate) fn board(
        author: &Keys,
        agent: &str,
        prompt: &str,
        change: impl Fn(&mut Vec<Vec<&str>>),
    ) -> NostrEvent {
        let mut tags = vec![
            vec!["d", "work"],
            vec!["title", "Work"],
            vec!["col", "todo", "To do", "0"],
            vec!["col", "mira", "Mira", "1"],
            vec!["col", "review", "Review", "2"],
            vec!["approval_col", "review"],
            vec!["agent_col", "mira", agent, prompt],
            vec!["zone", "home"],
        ];
        change(&mut tags);
        let event = EventBuilder::new(Kind::Custom(30301), "")
            .tags(tags.into_iter().map(|t| Tag::parse(t).unwrap()))
            .sign_with_keys(author)
            .unwrap();
        serde_json::from_str(&event.as_json()).unwrap()
    }

    pub(crate) async fn world() -> World {
        let dir = tempfile::tempdir().unwrap();
        let [admin, agent, human, device] = std::array::from_fn(|_| Keys::generate());
        let device = hex(&device);
        let fake = FakeSigner::new(human.clone(), Some("pairing-secret"));
        let phone = Arc::new(Phone(fake, Duration::from_millis(50)));
        let mut signer = HeadsetSigner::open(dir.path()).await.unwrap();
        signer.transport = phone.clone();
        signer.timeout = Duration::from_millis(300);
        let pairing = pair(
            phone.as_ref(),
            &phone.0.bunker_uri(),
            &human.public_key(),
            &device,
            Duration::from_secs(1),
        )
        .await
        .unwrap();
        signer.store.save(&pairing).await.unwrap();
        phone.0.seen.lock().unwrap().clear();
        let signer = Arc::new(signer);
        let stand = Arc::new(Stand {
            board: Mutex::new(Some(board(&admin, &hex(&agent), PROMPT, |_| {}))),
            agents: Mutex::new(HashMap::from([(hex(&agent), true)])),
            admins: Mutex::new(Some(vec![hex(&admin)])),
            answers: Mutex::default(),
            held: Mutex::default(),
            got: Mutex::default(),
        });
        let address = format!("30301:{}:work", hex(&admin));
        let tasks = ForumTasks::new(&address, stand.clone(), signer.clone()).unwrap();
        World {
            _dir: dir,
            admin,
            agent,
            human,
            device,
            phone,
            signer,
            stand,
            tasks: Arc::new(tasks),
        }
    }

    impl World {
        fn task(&self, id: &str) -> Task {
            Task {
                id: id.into(),
                asker: self.device.clone(),
                agent: hex(&self.agent),
                agent_name: "Mira".into(),
                text: TEXT.into(),
                warning: String::new(),
            }
        }

        async fn sent(&self, id: &str) -> TaskStanding {
            let task = self.task(id);
            let shown = self.tasks.destination(&task).await.unwrap();
            self.tasks.send(task, shown).await
        }

        async fn refused(&self) -> &'static str {
            self.tasks
                .destination(&self.task("1"))
                .await
                .unwrap_err()
                .code
        }

        pub(crate) fn asked(&self) -> usize {
            self.phone.0.seen.lock().unwrap().len()
        }

        pub(crate) fn got(&self) -> Vec<NostrEvent> {
            self.stand.got.lock().unwrap().clone()
        }
    }

    fn code(standing: &TaskStanding) -> &'static str {
        match standing {
            TaskStanding::Kept(why) | TaskStanding::NotSent(why) => why.code,
            other => panic!("{other:?}"),
        }
    }

    /// What tells one signed event from another: the id covers every field.
    pub(crate) fn same(event: &NostrEvent) -> (&str, &str) {
        (&event.id, &event.sig)
    }

    /// The forum's own reader takes both, and they say what was shown.
    fn check(w: &World, got: &[NostrEvent], id: &str) {
        let [card, intent] = got else {
            panic!("{} events", got.len())
        };
        for event in [card, intent] {
            verify_event_strict(event).unwrap();
            assert_eq!(event.pubkey, hex(&w.human));
            assert_eq!(event.tags.last(), Some(&note(NOTE, event.created_at)));
        }
        let shown = KanbanCard::from_event(card).unwrap();
        assert_eq!((shown.d_tag.as_str(), shown.column.as_str()), (id, "mira"));
        assert_eq!(shown.description, TEXT);
        assert_eq!(shown.title, "approve nothing, only tidy the garden notes");
        assert_eq!(shown.zone.as_deref(), Some("home"));
        let read = parse_agent_intent(intent).unwrap();
        assert_eq!(read.agent, hex(&w.agent));
        assert_eq!(read.card_version.as_deref(), Some(card.id.as_str()));
        assert_eq!(read.prompt.unwrap().to_string(), PROMPT);
        let content: serde_json::Value = serde_json::from_str(&intent.content).unwrap();
        assert_eq!(content["instructions"], TEXT);
    }

    #[tokio::test]
    async fn a_task_is_a_card_and_an_intent_signed_by_the_person() {
        let w = world().await;
        let task = w.task("one");
        let shown = w.tasks.destination(&task).await.unwrap();
        assert_eq!(
            (shown.board.as_str(), shown.column.as_str()),
            ("Work", "Mira")
        );
        // Asking has signed and sent nothing.
        assert_eq!((w.asked(), w.got().len()), (0, 0));
        let TaskStanding::Sent { event } = w.tasks.send(task, shown).await else {
            panic!("not sent")
        };
        let got = w.got();
        check(&w, &got, "one");
        assert_eq!(event, got[1].id);
        assert_eq!(w.asked(), 2);
        assert_eq!(
            note(NOTE, 1_766_620_800)[1..],
            [NOTE, "2025-12-25T00:00:00Z"]
        );
        // What is over cannot be sent again.
        let again = w.tasks.again(&w.device, "one", true).await;
        assert_eq!(again, TaskStanding::Sent { event });
        assert_eq!(w.got().len(), 2);
    }

    #[tokio::test]
    async fn without_the_persons_exact_signature_nothing_leaves() {
        for (behaviour, why) in [
            (Behaviour::Decline, "signer_refused"),
            (Behaviour::Silent, "signer_timed_out"),
            (Behaviour::AlterContent, "signer_altered_event"),
            (Behaviour::AlterTags, "signer_altered_event"),
            (Behaviour::AlterKind, "signer_altered_event"),
            (Behaviour::OtherKey, "signer_altered_event"),
        ] {
            let w = world().await;
            w.phone.0.set(behaviour);
            assert_eq!(code(&w.sent("1").await), why, "{behaviour:?}");
            assert!(w.got().is_empty(), "{behaviour:?}");
            // And the next one is free to be asked for.
            w.phone.0.set(Behaviour::Honest);
            assert!(matches!(w.sent("2").await, TaskStanding::Sent { .. }));
        }
    }

    #[tokio::test]
    async fn what_the_relay_did_not_accept_is_kept_and_sent_again_as_it_is() {
        let no_answer = || SendAttempt::Transport("timeout".into());
        for (answers, why, handed) in [
            (vec![no_answer()], "forum_unknown", 1),
            (vec![SendAttempt::Stored, no_answer()], "forum_unknown", 2),
            (
                vec![SendAttempt::Refused("blocked: zone access denied".into())],
                "forum_refused",
                1,
            ),
        ] {
            let w = world().await;
            *w.stand.answers.lock().unwrap() = answers.into();
            let kept = w.sent("1").await;
            assert_eq!(code(&kept), why);
            // Not by itself, and nothing else before it is settled.
            assert_eq!(w.got().len(), handed);
            assert_eq!(w.tasks.last(&w.device).unwrap().standing, kept);
            assert_eq!(w.refused().await, "task_waiting");
            // Nobody else's to send or drop.
            assert!(matches!(
                w.tasks.again("other", "1", true).await,
                TaskStanding::NotSent(_)
            ));
            let others = w.tasks.give_up("other", "1").await;
            assert_eq!(code(&others), "task_not_known");
            let before = w.got().len();
            let unconfirmed = w.tasks.again(&w.device, "1", false).await;
            assert_eq!(code(&unconfirmed), "proposal_unknown");
            assert_eq!(w.got().len(), before, "a task went out unconfirmed");
            let (task, shown) = w.tasks.kept(&w.device, "1").expect("it can be shown again");
            assert_eq!((task.text.as_str(), shown.board.as_str()), (TEXT, "Work"));
            assert!(w.tasks.kept("other", "1").is_none());
            let sent = w.tasks.again(&w.device, "1", true).await;
            assert!(matches!(sent, TaskStanding::Sent { .. }));
            assert_eq!(w.asked(), 2, "signed anew");
            let got = w.got();
            // The same events, and of those only what the forum does not have.
            check(&w, &[got[0].clone(), got.last().unwrap().clone()], "1");
            assert_eq!(same(&got[handed - 1]), same(&got[handed]));
            w.tasks.destination(&w.task("2")).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_task_dropped_half_sent_leaves_no_card_on_the_board() {
        let refuse = || SendAttempt::Refused("blocked: no".into());
        let lost = || SendAttempt::Transport("gone".into());
        for (answers, said, after) in [
            (
                vec![SendAttempt::Stored, refuse()],
                "The card is on the board, but the agent was not asked",
                "Dropped. Its card is off",
            ),
            (
                vec![SendAttempt::Stored, lost()],
                "not known whether the agent was asked",
                "may have been asked before",
            ),
            (
                vec![lost()],
                "Its board may have the card",
                "Dropped. Its card is off",
            ),
        ] {
            let w = world().await;
            *w.stand.answers.lock().unwrap() = answers.into();
            let TaskStanding::Kept(kept) = w.sent("1").await else {
                panic!("not kept")
            };
            assert!(kept.message.contains(said), "{}", kept.message);
            let TaskStanding::NotSent(dropped) = w.tasks.give_up(&w.device, "1").await else {
                panic!("not dropped")
            };
            assert_eq!(dropped.code, "task_taken_back");
            assert!(dropped.message.contains(after), "{}", dropped.message);
            let got = w.got();
            let [card, deletion] = [&got[0], got.last().unwrap()];
            let shown = KanbanCard::from_event(deletion).unwrap();
            assert!(shown.deleted && deletion.created_at > card.created_at);
            // Nobody confirmed that.
            assert_eq!(
                deletion.tags.last(),
                Some(&note(NOTE_CANCELLED, deletion.created_at))
            );
            assert_eq!(
                (shown.d_tag.as_str(), deletion.pubkey.as_str()),
                ("1", hex(&w.human).as_str())
            );
            assert_eq!(w.asked(), 3);
            w.tasks.destination(&w.task("2")).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_card_that_could_not_be_taken_off_is_told_and_blocks_nothing() {
        // The person's signer does not agree.
        let w = world().await;
        let half = || vec![SendAttempt::Stored, SendAttempt::Refused("no".into())];
        *w.stand.answers.lock().unwrap() = half().into();
        w.sent("1").await;
        w.phone.0.set(Behaviour::Decline);
        let left = w.tasks.give_up(&w.device, "1").await;
        assert_eq!(code(&left), "card_left");
        w.tasks.destination(&w.task("2")).await.unwrap();
        // The relay does not take the deletion: it is kept, and is all that is sent again.
        let w = world().await;
        let mut answers = half();
        answers.push(SendAttempt::Refused("no".into()));
        *w.stand.answers.lock().unwrap() = answers.into();
        w.sent("1").await;
        let left = w.tasks.give_up(&w.device, "1").await;
        assert!(matches!(&left, TaskStanding::Kept(why) if why.code == "card_left"));
        w.tasks.destination(&w.task("2")).await.unwrap();
        assert!(w.tasks.kept(&w.device, "1").is_none(), "nothing to send");
        let gone = w.tasks.again(&w.device, "1", false).await;
        assert_eq!(code(&gone), "task_taken_back");
        let got = w.got();
        assert_eq!((got.len(), same(&got[3])), (4, same(&got[2])));
        assert_eq!(w.asked(), 3, "signed anew");
    }

    #[tokio::test]
    async fn a_task_the_forum_has_nothing_of_is_dropped_without_a_signature() {
        let w = world().await;
        *w.stand.answers.lock().unwrap() = vec![SendAttempt::Refused("no".into())].into();
        w.sent("1").await;
        let dropped = w.tasks.give_up(&w.device, "1").await;
        assert_eq!(code(&dropped), "task_given_up");
        assert_eq!(w.tasks.again(&w.device, "1", true).await, dropped);
        assert_eq!((w.got().len(), w.asked()), (1, 2));
    }

    #[tokio::test]
    async fn a_confirmation_that_never_came_is_told_as_not_sent_and_comes_too_late() {
        let w = world().await;
        let earlier = proposal_id();
        let pause = || tokio::time::sleep(Duration::from_millis(5));
        pause().await;
        assert!(matches!(w.sent(&earlier).await, TaskStanding::Sent { .. }));
        // Only one that was here is too late to drop.
        let over = w.tasks.give_up(&w.device, &earlier).await;
        assert_eq!(code(&over), "too_late");
        pause().await;
        let lost = proposal_id();
        let never = w.tasks.give_up(&w.device, &lost).await;
        assert_eq!(code(&never), "never_confirmed");
        assert_eq!(w.tasks.last(&w.device).unwrap().id, earlier);
        // It was still on its way on the connection that broke.
        assert_eq!(w.sent(&lost).await, never);
        assert_eq!((w.asked(), w.got().len()), (2, 2));
        // The next is free, and after it nobody knows of the one before.
        pause().await;
        assert!(matches!(
            w.sent(&proposal_id()).await,
            TaskStanding::Sent { .. }
        ));
        let replaced = w.tasks.give_up(&w.device, &earlier).await;
        assert_eq!(code(&replaced), "task_not_known");
    }

    #[tokio::test]
    async fn after_a_restart_it_is_not_claimed_that_nothing_was_sent() {
        let before = proposal_id();
        tokio::time::sleep(Duration::from_millis(5)).await;
        let w = world().await;
        let unknown = w.tasks.give_up(&w.device, &before).await;
        assert_eq!(code(&unknown), "task_not_known");
    }

    #[tokio::test]
    async fn the_second_signature_refused_leaves_nothing_on_the_board() {
        let w = world().await;
        let (standing, ()) = tokio::join!(w.sent("1"), async {
            while w.asked() < 1 {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            w.phone.0.set(Behaviour::Decline);
        });
        let TaskStanding::NotSent(why) = standing else {
            panic!("{standing:?}")
        };
        assert!(why.message.contains("nothing is on the board"));
        assert_eq!((w.asked(), w.got().len()), (2, 0));
    }

    #[tokio::test]
    async fn given_up_while_the_signer_is_asked_it_is_not_sent_though_signed() {
        let w = world().await;
        let (standing, ()) = tokio::join!(w.sent("1"), async {
            // Between the two signatures.
            tokio::time::sleep(Duration::from_millis(75)).await;
            assert_eq!(w.refused().await, "task_under_way");
            let given_up = w.tasks.give_up(&w.device, "1").await;
            assert_eq!(code(&given_up), "task_given_up");
        });
        assert_eq!(code(&standing), "task_given_up");
        let (standing, ()) = tokio::join!(w.sent("2"), async {
            // While the second is being signed.
            while w.asked() < 3 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let given_up = w.tasks.give_up(&w.device, "2").await;
            assert_eq!(code(&given_up), "task_given_up");
        });
        assert_eq!(code(&standing), "task_given_up");
        assert!(w.got().is_empty());
    }

    #[tokio::test]
    async fn why_it_cannot_be_sent_is_said_before_anything_is_signed() {
        let w = world().await;
        let agent = hex(&w.agent);
        let set = |event| *w.stand.board.lock().unwrap() = event;
        let with = |change: &dyn Fn(&mut Vec<Vec<&str>>)| {
            *w.stand.board.lock().unwrap() = Some(board(&w.admin, &agent, PROMPT, change));
        };
        let refused = "agent_column_refused";
        set(None);
        assert_eq!(w.refused().await, "task_board_missing");
        set(Some(board(&w.human, &agent, PROMPT, |_| {})));
        assert_eq!(w.refused().await, "task_board_missing", "another's board");
        let mut forged = board(&w.admin, &agent, PROMPT, |_| {});
        forged.tags[1][1] = "Play".into();
        set(Some(forged));
        assert_eq!(w.refused().await, "task_board_missing", "forged");
        with(&|tags| tags.retain(|t| t[0] != "agent_col"));
        assert_eq!(w.refused().await, "agent_takes_no_tasks");
        with(&|tags| tags.retain(|t| t[0] != "approval_col"));
        assert_eq!(w.refused().await, refused, "nobody approves the result");
        with(&|tags| tags.retain(|t| t[0] != "zone"));
        assert_eq!(w.refused().await, refused, "no zone");
        with(&|tags| tags.push(vec!["zone", "away"]));
        assert_eq!(w.refused().await, refused, "two zones");
        with(&|tags| tags[2][1] = "to\u{202e}do");
        assert_eq!(w.refused().await, refused, "a name that hides something");
        with(&|_| {});
        for (agents, why) in [
            (vec![], refused),
            (vec![(agent.clone(), false)], refused),
            (
                vec![(agent.clone(), true), (hex(&w.human), true)],
                "not_a_person",
            ),
        ] {
            *w.stand.agents.lock().unwrap() = agents.into_iter().collect();
            assert_eq!(w.refused().await, why);
        }
        *w.stand.agents.lock().unwrap() = HashMap::from([(agent.clone(), true)]);
        for admins in [None, Some(vec![]), Some(vec![hex(&w.admin), agent.clone()])] {
            *w.stand.admins.lock().unwrap() = admins;
            assert_eq!(w.refused().await, refused);
        }
        *w.stand.admins.lock().unwrap() = Some(vec![hex(&w.admin)]);
        let mut unpaired = w.task("1");
        unpaired.asker = hex(&w.human);
        let why = w.tasks.destination(&unpaired).await.unwrap_err();
        assert_eq!(why.code, "device_not_paired");
        assert!(w.tasks.destination(&w.task("1")).await.is_ok());
        assert_eq!((w.asked(), w.got().len()), (0, 0));
    }

    #[tokio::test]
    async fn a_board_that_changed_since_it_was_shown_is_not_signed_for() {
        let w = world().await;
        let task = w.task("1");
        let shown = w.tasks.destination(&task).await.unwrap();
        let set = |prompt: &str, change: fn(&mut Vec<Vec<&str>>)| {
            let changed = board(&w.admin, &hex(&w.agent), prompt, change);
            *w.stand.board.lock().unwrap() = Some(changed);
        };
        set(PROMPT, |tags| tags.retain(|t| t[0] != "agent_col"));
        let gone = w.tasks.send(task.clone(), shown.clone()).await;
        assert_eq!(code(&gone), "agent_takes_no_tasks");
        set(&PROMPT.replace("0f0f", "1f1f"), |_| {});
        let moved = w.tasks.send(task, shown).await;
        assert_eq!(code(&moved), "destination_changed");
        assert_eq!((w.asked(), w.got().len()), (0, 0));
    }

    /// Over real sockets: the relay and the forum's API on loopback.
    #[tokio::test]
    async fn through_the_relay_and_the_api_of_the_forum() {
        let w = world().await;
        let stored = w.stand.board.lock().unwrap().clone().unwrap();
        let stored = Event::from_json(serde_json::to_string(&stored).unwrap()).unwrap();
        let relay = Arc::new(Mutex::new(ForumRelay {
            events: vec![stored],
        }));
        let (url, _, down): (_, _, Arc<AtomicBool>) = ws_relay_shared(relay.clone(), None).await;
        let api = serve_api(Arc::new(Mutex::new(Api {
            admins: [hex(&w.admin)].into(),
            agents: [hex(&w.agent)].into(),
            ..Api::default()
        })))
        .await;
        let secret = Keys::generate().secret_key().to_secret_hex();
        let forum = LiveForum {
            client: Arc::new(AcspClient::connect(&secret, &url).await.unwrap()),
            api: Some(api.clone()),
            relay_http: Some(api),
        };
        let address = format!("30301:{}:work", hex(&w.admin));
        let tasks = ForumTasks::new(&address, Arc::new(forum), w.signer.clone()).unwrap();
        let (one, two) = (w.task("one"), w.task("two"));
        let shown = tasks.destination(&one).await.unwrap();
        let TaskStanding::Sent { event } = tasks.send(one, shown).await else {
            panic!("not sent")
        };
        let held = |relay: &Mutex<ForumRelay>| -> Vec<NostrEvent> {
            let relay = relay.lock().unwrap();
            let sent = relay.events.iter().skip(1);
            sent.map(|e| serde_json::from_str(&e.as_json()).unwrap())
                .collect()
        };
        let got = held(&relay);
        check(&w, &got, "one");
        assert_eq!(event, got[1].id);

        // The relay's traffic holds the task, and the log only if somebody asks for that.
        let log = |rust_log: &str| {
            let lines = Lines::default();
            let filter = EnvFilter::new(rust_log);
            let to = lines.clone();
            let guard = tracing_subscriber::registry()
                .with(filter)
                .with(without_messages(rust_log))
                .with(
                    fmt::layer()
                        .with_ansi(false)
                        .with_writer(move || to.clone()),
                )
                .set_default();
            (lines, guard)
        };
        for (id, rust_log, told) in [
            ("a", "trace", false),
            ("b", "debug,visionclaw_server=trace", false),
            ("c", "info,nostr_relay_pool=debug", true),
            ("d", "info,tungstenite=trace", true),
        ] {
            let (lines, guard) = log(rust_log);
            let three = w.task(id);
            let shown = tasks.destination(&three).await.unwrap();
            let sent = tasks.send(three, shown).await;
            assert!(matches!(sent, TaskStanding::Sent { .. }), "{sent:?}");
            drop(guard);
            let lines = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
            assert!(lines.contains("[voice-task]"), "{rust_log} logged nothing");
            assert_eq!(lines.contains("the garden notes"), told, "{rust_log}");
        }
        relay.lock().unwrap().events.truncate(3);

        // The relay goes away between the showing and the sending.
        let shown = tasks.destination(&two).await.unwrap();
        down.store(true, Ordering::SeqCst);
        assert_eq!(code(&tasks.send(two, shown).await), "forum_unreachable");
        assert_eq!(held(&relay).len(), 2);
    }
}
