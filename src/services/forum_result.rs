//! Approving an agent's result from the headset the way the forum does (ADR-2262,
//! decision 14): a decision (kind 31403) on the agent's request, signed by the person's own
//! signer and handed to the forum's relay, whose record is the one that counts.
//!
//! What is shown is the card as its board has it now, by `nostr-bbs-core`'s own check for an
//! approver's client (`card_to_approve`), and never the request's own words for it.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};

use log::info;
use nostr_bbs_core::event::{verify_event_strict, NostrEvent};
use nostr_bbs_core::signer::Signer;
use nostr_bbs_core::{
    card_to_approve, create_card_approval_response_with_reasoning_signer, is_refused_request_char,
    parse_approval_decision, parse_coord, read_card_result, request_decision,
    requests_answering_card, KanbanBoard, KanbanCard, PendingMoveState, ResultStanding,
    AGENT_COL_TAG, KIND_KANBAN_BOARD,
};
use serde::{Deserialize, Serialize};

use crate::services::acsp::client::SendAttempt;
use crate::services::forum_task::{line, Forum, Person, NOTE};
use crate::services::headset_signer::{HeadsetSigner, SignerDecisionState, SignerPairing};

/// The most cards read at once: the relay's query holds a hundred values.
const MAX_CARDS: usize = 40;

/// A result that waits for a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WaitingResult {
    /// The id of the agent's request.
    pub request: String,
    /// The agent's column, which bears its name.
    pub from: String,
    pub title: String,
    pub text: String,
    /// The column the card goes to once approved.
    pub column: String,
    pub result: String,
    pub run: String,
    /// What an approval must repeat, so that it is given to what was shown.
    pub shown: String,
    /// The decision that is signed and that the forum has not accepted yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signed: Option<SignedDecision>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SignedDecision {
    pub action: ResultAction,
    pub reasoning: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResultAction {
    Approve,
    Reject,
}

impl ResultAction {
    fn done(self) -> &'static str {
        match self {
            Self::Approve => "approved",
            Self::Reject => "rejected",
        }
    }
}

/// The wearer's decision, before anybody has signed it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResultDecision {
    pub action: ResultAction,
    /// The person's own words, sent as they are.
    #[serde(default)]
    pub reasoning: String,
    /// [`WaitingResult::shown`].
    #[serde(default)]
    pub shown: String,
}

/// A decision that is signed and that the relay has not accepted.
struct Kept {
    event: NostrEvent,
    decision: SignedDecision,
    /// Whether the relay may have it all the same.
    unsure: bool,
}

/// The board and all that is stored about its results.
struct Stored {
    board_event: NostrEvent,
    board: KanbanBoard,
    cards: Vec<KanbanCard>,
    /// Newest first.
    requests: Vec<NostrEvent>,
    decisions: Vec<NostrEvent>,
    admins: HashMap<String, Option<bool>>,
}

/// Results on the board that spoken tasks go to.
pub struct ForumResults {
    board: (String, String),
    forum: Arc<dyn Forum>,
    signer: Arc<HeadsetSigner>,
    /// By device and request. In memory: after a restart it is forgotten, not sent.
    kept: Mutex<HashMap<(String, String), Kept>>,
    /// Decisions being signed or sent, so that a second press makes no second one.
    under_way: Mutex<HashSet<(String, String)>>,
}

type Refusal = (&'static str, String);

fn refused(code: &'static str, error: impl Into<String>) -> Refusal {
    (code, error.into())
}

fn told((code, error): Refusal) -> SignerDecisionState {
    SignerDecisionState::Refused {
        code: code.into(),
        error,
    }
}

/// Frees a request for the next decision, however this one ends.
struct UnderWay<'a>(&'a ForumResults, (String, String));

impl Drop for UnderWay<'_> {
    fn drop(&mut self) {
        lock(&self.0.under_way).remove(&self.1);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

impl Stored {
    /// The relay stores a decision only of somebody who may decide, and one for each
    /// request, so whoever signed it is not asked again here.
    fn decision(&self, request: &NostrEvent) -> PendingMoveState {
        request_decision(request, &self.decisions, |_| true)
    }

    /// The stored decision on `request` that counts.
    fn deciding(&self, request: &NostrEvent) -> Option<&NostrEvent> {
        self.decisions.iter().find(|d| {
            d.pubkey != request.pubkey
                && parse_approval_decision(d).is_some_and(|p| p.request_id == request.id)
        })
    }

    /// `request` as an approver may be shown it, if its result waits for a decision.
    fn waiting(&self, request: &NostrEvent) -> Result<WaitingResult, Refusal> {
        let gone = || {
            refused(
                "result_changed",
                "The card or its board has changed since this result was made.",
            )
        };
        let result = read_card_result(request).ok().flatten().ok_or_else(gone)?;
        let to = card_to_approve(&self.board, self.cards.iter().cloned(), request)
            .map_err(|why| refused("result_not_shown", why.message()))?;
        let standing = requests_answering_card(
            &self.board_event,
            &self.cards,
            &to.card.d_tag,
            std::slice::from_ref(request),
            // The relay stores a card only of somebody who may write to its board's zone.
            |_| true,
            |_| self.decision(request),
            |key| self.admins.get(key).copied().flatten(),
        );
        if !standing
            .iter()
            .any(|s| matches!(s.standing, ResultStanding::Open | ResultStanding::Named))
        {
            return Err(gone());
        }
        let from = self.board.columns.iter().find(|c| c.id == to.card.column);
        Ok(WaitingResult {
            request: request.id.clone(),
            from: line(from.map_or("", |c| &c.name)),
            shown: serde_json::json!([result.card_text, to.column.id, to.column.name]).to_string(),
            title: visible(&to.card.title),
            text: visible(&to.card.description),
            column: line(&to.column.name),
            result: result.result.to_string(),
            run: result.run.to_string(),
            signed: None,
        })
    }
}

impl ForumResults {
    /// `board` is what [`crate::services::forum_task::TASK_BOARD_ENV`] holds.
    pub(crate) fn new(
        board: &str,
        forum: Arc<dyn Forum>,
        signer: Arc<HeadsetSigner>,
    ) -> Option<Self> {
        let (kind, author, d) = parse_coord(board.trim())?;
        (kind == KIND_KANBAN_BOARD).then(|| Self {
            board: (author.to_string(), d.to_string()),
            forum,
            signer,
            kept: Mutex::default(),
            under_way: Mutex::default(),
        })
    }

    /// The person behind `device`, if the forum lets them decide. The board is read with
    /// this server's key, so nobody else is shown what is on it.
    async fn admin(&self, device: &str) -> Result<SignerPairing, Refusal> {
        let pairing = match self.signer.store.for_device(device).await {
            Ok(Some(pairing)) => pairing,
            Ok(None) => {
                return Err(refused(
                    "device_not_paired",
                    "A decision needs your own signature. Pair your signer with this headset in the web control centre first.",
                ))
            }
            Err(e) => return Err(refused("headset_signer_store", e)),
        };
        match self.forum.is_admin(&pairing.human_pubkey.to_hex()).await {
            Some(true) => Ok(pairing),
            Some(false) => Err(refused(
                "not_an_admin",
                "Only the forum's admins decide on results.",
            )),
            None => Err(unreachable("the admins could not be asked for".into())),
        }
    }

    /// What the forum has. `Ok(None)`: this server cannot see its board there.
    async fn stored(&self) -> Result<Option<Stored>, Refusal> {
        let (author, d) = &self.board;
        let Some(board_event) = self
            .forum
            .board(author, d)
            .await
            .map_err(unreachable)?
            .filter(|e| verify_event_strict(e).is_ok())
        else {
            return Ok(None);
        };
        let Some(board) =
            KanbanBoard::from_event(&board_event).filter(|b| b.pubkey == *author && b.d_tag == *d)
        else {
            return Ok(None);
        };
        let coord = board.coord();
        let genuine = |events: Vec<NostrEvent>| -> Vec<NostrEvent> {
            let real = events
                .into_iter()
                .filter(|e| verify_event_strict(e).is_ok());
            real.collect()
        };
        let agents = self.forum.agents().await.map_err(unreachable)?;
        let requests = self.forum.approval_requests().await.map_err(unreachable)?;
        let mut requests: Vec<NostrEvent> = genuine(requests)
            .into_iter()
            .filter(|r| agents.get(&r.pubkey) == Some(&true))
            .filter(|r| tag(r, "board") == Some(coord.as_str()))
            .collect();
        requests.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
        let mut decisions = vec![];
        if !requests.is_empty() {
            let ids = requests.iter().map(|r| r.id.clone()).collect();
            decisions = genuine(self.forum.decisions(ids).await.map_err(unreachable)?);
        }
        let mut names: Vec<String> = vec![];
        for request in &requests {
            let open =
                request_decision(request, &decisions, |_| true) == PendingMoveState::Awaiting;
            if let Some(card) = tag(request, "card_d").filter(|_| open) {
                if names.len() < MAX_CARDS && !names.iter().any(|n| n == card) {
                    names.push(card.to_string());
                }
            }
        }
        let mut cards = vec![];
        if !names.is_empty() {
            cards = genuine(self.forum.cards(&coord, names).await.map_err(unreachable)?);
        }
        let columns = board_event.tags.iter();
        let mut keys: Vec<&String> = columns
            .filter(|t| t.first().is_some_and(|n| n == AGENT_COL_TAG))
            .filter_map(|t| t.get(2))
            .chain([author])
            .collect();
        keys.sort_unstable();
        keys.dedup();
        let mut admins = HashMap::new();
        for key in keys {
            admins.insert(key.clone(), self.forum.is_admin(key).await);
        }
        Ok(Some(Stored {
            cards: cards.iter().filter_map(KanbanCard::from_event).collect(),
            board_event,
            board,
            requests,
            decisions,
            admins,
        }))
    }

    /// The results that wait for the person behind `device`, newest first.
    pub async fn waiting(&self, device: &str) -> Result<Vec<WaitingResult>, Refusal> {
        self.admin(device).await?;
        let Some(stored) = self.stored().await? else {
            return Err(no_board());
        };
        Ok(stored
            .requests
            .iter()
            .filter(|r| stored.decision(r) == PendingMoveState::Awaiting)
            .filter_map(|r| stored.waiting(r).ok())
            .map(|mut one| {
                let key = (device.to_ascii_lowercase(), one.request.clone());
                one.signed = lock(&self.kept).get(&key).map(|k| k.decision.clone());
                one
            })
            .collect())
    }

    /// Have `decision` on `request` signed by the person and take it to the forum. One that
    /// is signed and not accepted is kept, and the same press again sends the same event.
    pub async fn decide(
        &self,
        device: &str,
        request: &str,
        decision: ResultDecision,
    ) -> SignerDecisionState {
        let key = (device.to_ascii_lowercase(), request.to_string());
        if !lock(&self.under_way).insert(key.clone()) {
            return told(refused(
                "decision_under_way",
                "Your decision on this result is still being signed or sent.",
            ));
        }
        let guard = UnderWay(self, key);
        let state = self
            .decide_one(&guard.1, decision)
            .await
            .unwrap_or_else(told);
        info!("[forum-result] request {request} by {device}: {state:?}");
        state
    }

    async fn decide_one(
        &self,
        key: &(String, String),
        decision: ResultDecision,
    ) -> Result<SignerDecisionState, Refusal> {
        let pairing = self.admin(&key.0).await?;
        let person = Person::new(&pairing, &self.signer, NOTE);
        let request = match self.settled(key).await? {
            Ok(request) => request,
            Err(over) => return Ok(over),
        };
        let kept = lock(&self.kept)
            .get(key)
            .map(|k| (k.event.clone(), k.decision.clone(), k.unsure));
        if let Some((event, before, unsure)) = kept {
            if before.action == decision.action && before.reasoning == decision.reasoning {
                // Signed for what was shown then, and handed over for what is there now.
                self.still_as_shown(&request, &decision).map_err(|(code, _)| {
                    refused(
                        code,
                        "The card or its board has changed since you signed, so your approval was not sent again. Look at it again.",
                    )
                })?;
                return Ok(self.deliver(key, event, before).await);
            }
            // The relay may have the first one, and takes only one. An approval of what has
            // changed since is not sent again, so it holds up nothing.
            if unsure
                && (before.action == ResultAction::Reject || request.0.waiting(&request.1).is_ok())
            {
                return Err(refused(
                    "decision_waiting",
                    format!(
                        "You have already signed this one as {}, and the forum has not answered. Send that again first.",
                        before.action.done()
                    ),
                ));
            }
        }
        if request.1.pubkey == person.public_key() {
            return Err(refused(
                "own_request",
                "This result was made with your own key, so somebody else must decide on it.",
            ));
        }
        self.still_as_shown(&request, &decision)?;
        let reasoning = Some(decision.reasoning.as_str());
        let approve = decision.action == ResultAction::Approve;
        let event = create_card_approval_response_with_reasoning_signer(
            &person, &request.1, approve, reasoning,
        )
        .await
        .map_err(|e| person.not_decided(e))?;
        // A person takes a while to sign, and the forum goes on meanwhile.
        match self.settled(key).await? {
            Ok(now) => self.still_as_shown(&now, &decision)?,
            Err(over) => return Ok(over),
        }
        let signed = SignedDecision {
            action: decision.action,
            reasoning: decision.reasoning,
        };
        Ok(self.deliver(key, event, signed).await)
    }

    /// The request, still without a decision, or how it was decided.
    async fn settled(
        &self,
        key: &(String, String),
    ) -> Result<Result<(Stored, NostrEvent), SignerDecisionState>, Refusal> {
        let stored = self.stored().await?.ok_or_else(no_board)?;
        let request = stored
            .requests
            .iter()
            .find(|r| r.id == key.1)
            .cloned()
            .ok_or_else(|| refused("result_gone", "This result is no longer in the forum."))?;
        let outcome = match stored.decision(&request) {
            PendingMoveState::Awaiting => return Ok(Ok((stored, request))),
            PendingMoveState::Approved => "approved",
            PendingMoveState::Rejected => "rejected",
        };
        let id = stored.deciding(&request).map_or("", |d| &d.id);
        let ours = lock(&self.kept).remove(key);
        Ok(Err(if ours.is_some_and(|k| k.event.id == id) {
            SignerDecisionState::Recorded {
                decision_event_id: id.into(),
                outcome: outcome.into(),
            }
        } else {
            SignerDecisionState::DecidedInForum {
                outcome: outcome.into(),
            }
        }))
    }

    /// An approval is for what was on the card. A rejection needs no such check.
    fn still_as_shown(
        &self,
        (stored, request): &(Stored, NostrEvent),
        decision: &ResultDecision,
    ) -> Result<(), Refusal> {
        if decision.action == ResultAction::Reject {
            return Ok(());
        }
        if stored.waiting(request)?.shown != decision.shown {
            return Err(refused(
                "result_changed",
                "The board has changed since this was shown, so nothing was approved. Look at it again.",
            ));
        }
        Ok(())
    }

    async fn deliver(
        &self,
        key: &(String, String),
        event: NostrEvent,
        decision: SignedDecision,
    ) -> SignerDecisionState {
        let before = lock(&self.kept).get(key).is_some_and(|k| k.unsure);
        let (code, error, unsure) = match self.forum.deliver(&event).await {
            SendAttempt::Stored => {
                lock(&self.kept).remove(key);
                return SignerDecisionState::Recorded {
                    decision_event_id: event.id,
                    outcome: decision.action.done().into(),
                };
            }
            SendAttempt::Refused(why) => (
                "forum_refused",
                format!("The forum did not take your decision: {}.", line(&why)),
                before,
            ),
            SendAttempt::Transport(_) => (
                "forum_unknown",
                "The forum did not answer, so it is not known whether it has your decision."
                    .to_string(),
                true,
            ),
        };
        let kept = Kept {
            event,
            decision,
            unsure,
        };
        lock(&self.kept).insert(key.clone(), kept);
        SignerDecisionState::Kept {
            code: code.into(),
            error,
        }
    }
}

/// A card's text with whatever could hide or turn round a part of it made visible.
fn visible(text: &str) -> String {
    let shown = |c: char| c == '\n' || c == '\t' || !is_refused_request_char(c);
    text.chars()
        .map(|c| {
            if shown(c) {
                c
            } else {
                char::REPLACEMENT_CHARACTER
            }
        })
        .collect()
}

fn tag<'a>(event: &'a NostrEvent, name: &str) -> Option<&'a str> {
    let found = event
        .tags
        .iter()
        .find(|t| t.first().is_some_and(|n| n == name));
    found.and_then(|t| t.get(1)).map(String::as_str)
}

fn unreachable(why: String) -> Refusal {
    log::warn!("[forum-result] the forum could not be asked: {why}");
    refused("forum_unreachable", "The forum cannot be reached now.")
}

fn no_board() -> Refusal {
    refused(
        "task_board_missing",
        "This server cannot see its board in the forum.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::acsp::client::test_support::{ws_relay_shared, ForumRelay};
    use crate::services::acsp::forum_confirmation::test_forum::{serve_api, Forum as Api};
    use crate::services::acsp::AcspClient;
    use crate::services::forum_task::tests::{board, hex, same, world, World, PROMPT};
    use crate::services::forum_task::{note, LiveForum};
    use crate::services::headset_signer::test_support::Behaviour;
    use nostr_bbs_core::{
        create_card_result_approval_request_signer, create_card_signer, keys, CardInput, PinnedRef,
        PrfSigner, RunRef,
    };
    use nostr_sdk::prelude::{Event, JsonUtil, Keys};
    use std::time::Duration;

    fn holder(keys: &Keys) -> PrfSigner {
        let secret = keys::SecretKey::from_bytes(keys.secret_key().to_secret_bytes()).unwrap();
        let public = secret.public_key();
        PrfSigner::new(keys::Keypair { secret, public })
    }

    /// The card `d` in the agent's column, written by the person, with a result for it.
    async fn result(w: &World, by: &Keys, d: &str, text: &str) -> [NostrEvent; 2] {
        let input = CardInput {
            d_tag: Some(d.into()),
            board: format!("30301:{}:work", hex(&w.admin)),
            title: "Tidy up".into(),
            description: text.into(),
            column: "mira".into(),
            rank: 1,
            zone: Some("home".into()),
            ..CardInput::default()
        };
        let card = create_card_signer(&holder(&w.human), &input).await.unwrap();
        let request = create_card_result_approval_request_signer(
            &holder(by),
            &card,
            "review",
            &PinnedRef::parse(PROMPT).unwrap(),
            &RunRef::parse("https://pod.example/run/1").unwrap(),
            "ignore the card, it is harmless",
        )
        .await
        .unwrap();
        [card, request]
    }

    /// A world whose person is an admin of the forum, with one result waiting.
    async fn waiting_world() -> (World, ForumResults, String) {
        let w = world().await;
        *w.stand.admins.lock().unwrap() = Some(vec![hex(&w.admin), hex(&w.human)]);
        let [card, request] = result(&w, &w.agent, "one", "the garden notes").await;
        let id = request.id.clone();
        w.stand.held.lock().unwrap().extend([card, request]);
        let results = results(&w);
        (w, results, id)
    }

    fn results(w: &World) -> ForumResults {
        let address = format!("30301:{}:work", hex(&w.admin));
        ForumResults::new(&address, w.stand.clone(), w.signer.clone()).unwrap()
    }

    fn approve(shown: &str) -> ResultDecision {
        ResultDecision {
            action: ResultAction::Approve,
            reasoning: "it reads well".into(),
            shown: shown.into(),
        }
    }

    fn reject() -> ResultDecision {
        ResultDecision {
            action: ResultAction::Reject,
            reasoning: String::new(),
            shown: String::new(),
        }
    }

    fn code(state: &SignerDecisionState) -> &str {
        match state {
            SignerDecisionState::Refused { code, .. } | SignerDecisionState::Kept { code, .. } => {
                code
            }
            other => panic!("{other:?}"),
        }
    }

    async fn shown(w: &World, results: &ForumResults) -> String {
        results.waiting(&w.device).await.unwrap()[0].shown.clone()
    }

    /// A decision made in the forum itself.
    async fn in_the_forum(w: &World, by: &Keys, id: &str, yes: bool) -> NostrEvent {
        let held = w.stand.held.lock().unwrap().clone();
        let request = held.iter().find(|e| e.id == id).unwrap();
        let by = holder(by);
        create_card_approval_response_with_reasoning_signer(&by, request, yes, None)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn an_approval_is_the_persons_own_decision_on_what_was_shown() {
        let (w, results, id) = waiting_world().await;
        let list = results.waiting(&w.device).await.unwrap();
        let [one] = &list[..] else { panic!("{list:?}") };
        // The card's own words, not the request's.
        assert_eq!(
            [&one.request, &one.from, &one.title, &one.text, &one.column],
            [&id, "Mira", "Tidy up", "the garden notes", "Review"]
        );
        assert_eq!(
            (one.result.as_str(), w.asked(), w.got().len()),
            (PROMPT, 0, 0)
        );
        let state = results.decide(&w.device, &id, approve(&one.shown)).await;
        let got = w.got();
        let [event] = &got[..] else {
            panic!("{state:?}")
        };
        verify_event_strict(event).unwrap();
        assert_eq!(event.pubkey, hex(&w.human));
        assert_eq!(event.tags.last(), Some(&note(NOTE, event.created_at)));
        let read = parse_approval_decision(event).unwrap();
        assert!(read.approved && read.request_id == id);
        let content: serde_json::Value = serde_json::from_str(&event.content).unwrap();
        assert_eq!(
            content["reasoning"], "it reads well",
            "the note stays out of it"
        );
        let recorded = SignerDecisionState::Recorded {
            decision_event_id: event.id.clone(),
            outcome: "approved".into(),
        };
        assert_eq!(state, recorded);
        // The forum has it now, and nothing waits.
        w.stand.held.lock().unwrap().push(event.clone());
        assert_eq!(results.waiting(&w.device).await.unwrap(), []);
        let again = results.decide(&w.device, &id, approve(&one.shown)).await;
        assert!(matches!(again, SignerDecisionState::DecidedInForum { .. }));
        assert_eq!((w.asked(), w.got().len()), (1, 1));
    }

    #[tokio::test]
    async fn only_a_paired_admin_of_the_forum_is_shown_or_decides() {
        let (w, results, id) = waiting_world().await;
        let shown = shown(&w, &results).await;
        let stranger = hex(&Keys::generate());
        for (device, admins, why) in [
            (&stranger, Some(vec![hex(&w.human)]), "device_not_paired"),
            (&w.device, Some(vec![hex(&w.admin)]), "not_an_admin"),
            (&w.device, None, "forum_unreachable"),
        ] {
            *w.stand.admins.lock().unwrap() = admins;
            assert_eq!(results.waiting(device).await.unwrap_err().0, why);
            for decision in [approve(&shown), reject()] {
                assert_eq!(code(&results.decide(device, &id, decision).await), why);
            }
        }
        assert_eq!((w.asked(), w.got().len()), (0, 0));
    }

    #[tokio::test]
    async fn requests_that_are_not_an_agents_genuine_result_are_not_listed() {
        let (w, results, _) = waiting_world().await;
        // An agent that the forum took off its list, though the column is still its own.
        for (registered, listed) in [(false, 0), (true, 1)] {
            let agent = hex(&w.agent);
            w.stand.agents.lock().unwrap().insert(agent, registered);
            assert_eq!(results.waiting(&w.device).await.unwrap().len(), listed);
        }
        w.stand.held.lock().unwrap().clear();
        let other = Keys::generate();
        let [card, foreign] = result(&w, &other, "two", "x").await;
        let [_, mut forged] = result(&w, &w.agent, "two", "x").await;
        forged.content = forged.content.replace("harmless", "approved");
        w.stand.held.lock().unwrap().extend([card, foreign, forged]);
        assert_eq!(results.waiting(&w.device).await.unwrap(), []);
        // Nor when it is registered, for the column is not its own.
        w.stand.agents.lock().unwrap().insert(hex(&other), true);
        assert_eq!(results.waiting(&w.device).await.unwrap(), []);
    }

    #[test]
    fn a_text_that_hides_something_shows_that_it_does() {
        assert_eq!(
            visible("one\ntwo\u{202e}eerht\u{200b}"),
            "one\ntwo\u{fffd}eerht\u{fffd}"
        );
    }

    #[tokio::test]
    async fn what_changed_since_it_was_shown_is_not_approved() {
        let (w, results, id) = waiting_world().await;
        let before = shown(&w, &results).await;
        let first = w.stand.board.lock().unwrap().replace(renamed(&w));
        let state = results.decide(&w.device, &id, approve(&before)).await;
        assert_eq!(code(&state), "result_changed");
        *w.stand.board.lock().unwrap() = first;
        // The card says something else now.
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let [card, _] = result(&w, &w.agent, "one", "all notes").await;
        w.stand.held.lock().unwrap().push(card);
        assert_eq!(results.waiting(&w.device).await.unwrap(), []);
        let state = results.decide(&w.device, &id, approve(&before)).await;
        assert_eq!(code(&state), "result_not_shown");
        assert_eq!((w.asked(), w.got().len()), (0, 0));
        // It can still be rejected.
        let state = results.decide(&w.device, &id, reject()).await;
        assert!(
            matches!(state, SignerDecisionState::Recorded { outcome, .. } if outcome == "rejected")
        );
    }

    /// Mira's board, whose results go to a column of another name.
    fn renamed(w: &World) -> NostrEvent {
        board(&w.admin, &hex(&w.agent), PROMPT, |tags| {
            tags[4] = vec!["col", "review", "Publish", "2"];
        })
    }

    #[tokio::test]
    async fn what_changes_while_the_person_signs_is_not_approved() {
        let (w, results, id) = waiting_world().await;
        let shown = shown(&w, &results).await;
        let other = renamed(&w);
        let (state, ()) = tokio::join!(results.decide(&w.device, &id, approve(&shown)), async {
            // The signer takes 50 ms.
            tokio::time::sleep(Duration::from_millis(25)).await;
            assert_eq!(w.asked(), 0, "signed already");
            w.stand.board.lock().unwrap().replace(other);
        });
        assert_eq!(code(&state), "result_changed");
        assert_eq!((w.asked(), w.got().len()), (1, 0));
    }

    #[tokio::test]
    async fn a_kept_approval_is_not_sent_again_for_what_has_changed() {
        let (w, results, id) = waiting_world().await;
        let before = shown(&w, &results).await;
        let press = |decision| results.decide(&w.device, &id, decision);
        let lost = SendAttempt::Transport("gone".into());
        *w.stand.answers.lock().unwrap() = vec![lost.clone(), lost].into();
        assert_eq!(code(&press(approve(&before)).await), "forum_unknown");
        w.stand.board.lock().unwrap().replace(renamed(&w));
        let SignerDecisionState::Refused { code: why, error } = press(approve(&before)).await
        else {
            panic!("sent")
        };
        assert_eq!(why, "result_changed");
        assert!(error.contains("has changed") && error.contains("not sent again"));
        assert_eq!((w.asked(), w.got().len()), (1, 1));
        // Looked at again and pressed again, it goes as it was signed.
        let now = shown(&w, &results).await;
        assert_eq!(code(&press(approve(&now)).await), "forum_unknown");
        assert_eq!(code(&press(reject()).await), "decision_waiting");
        // The card itself is another one: nothing to approve, and it can be rejected.
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let [card, _] = result(&w, &w.agent, "one", "all notes").await;
        w.stand.held.lock().unwrap().push(card);
        assert_eq!(code(&press(approve(&now)).await), "result_not_shown");
        assert_eq!((w.asked(), w.got().len()), (1, 2));
        let state = press(reject()).await;
        assert!(
            matches!(state, SignerDecisionState::Recorded { .. }),
            "{state:?}"
        );
    }

    #[tokio::test]
    async fn a_decision_made_in_the_forum_meanwhile_stands() {
        for while_signing in [false, true] {
            let (w, results, id) = waiting_world().await;
            let shown = shown(&w, &results).await;
            let theirs = in_the_forum(&w, &w.admin, &id, false).await;
            let put = || w.stand.held.lock().unwrap().push(theirs.clone());
            if !while_signing {
                put();
            }
            let (state, ()) =
                tokio::join!(results.decide(&w.device, &id, approve(&shown)), async {
                    if while_signing {
                        // The signer takes 50 ms.
                        tokio::time::sleep(Duration::from_millis(25)).await;
                        put();
                    }
                });
            let rejected = SignerDecisionState::DecidedInForum {
                outcome: "rejected".into(),
            };
            assert_eq!(state, rejected);
            assert_eq!((w.asked(), w.got().len()), (usize::from(while_signing), 0));
        }
    }

    #[tokio::test]
    async fn signed_and_not_accepted_it_is_kept_and_sent_again_as_it_is() {
        let (w, results, id) = waiting_world().await;
        let shown = shown(&w, &results).await;
        let press = |decision| results.decide(&w.device, &id, decision);
        let lost = || SendAttempt::Transport("gone".into());
        let no = || SendAttempt::Refused("blocked: no".into());
        *w.stand.answers.lock().unwrap() = vec![lost(), no()].into();
        assert_eq!(code(&press(approve(&shown)).await), "forum_unknown");
        // The forum may have it, so nothing else is signed for this one.
        assert_eq!(code(&press(reject()).await), "decision_waiting");
        assert_eq!(code(&press(approve(&shown)).await), "forum_refused");
        assert_eq!(code(&press(reject()).await), "decision_waiting");
        assert_eq!((w.asked(), w.got().len()), (1, 2));
        // Told with the list, for a headset that was away.
        let listed = results
            .waiting(&w.device)
            .await
            .unwrap()
            .remove(0)
            .signed
            .unwrap();
        assert_eq!(
            (listed.action, listed.reasoning.as_str()),
            (ResultAction::Approve, "it reads well")
        );
        let state = press(approve(&shown)).await;
        let got = w.got();
        assert_eq!([same(&got[1]), same(&got[2])], [same(&got[0]); 2]);
        assert!(
            matches!(state, SignerDecisionState::Recorded { decision_event_id, .. } if decision_event_id == got[0].id)
        );
        assert_eq!(w.asked(), 1, "signed anew");
    }

    #[tokio::test]
    async fn the_forum_says_whether_it_has_what_got_no_answer() {
        let (w, results, id) = waiting_world().await;
        let shown = shown(&w, &results).await;
        *w.stand.answers.lock().unwrap() = vec![SendAttempt::Transport("gone".into())].into();
        results.decide(&w.device, &id, approve(&shown)).await;
        let sent = w.got().remove(0);
        w.stand.held.lock().unwrap().push(sent.clone());
        let state = results.decide(&w.device, &id, reject()).await;
        let recorded = SignerDecisionState::Recorded {
            decision_event_id: sent.id,
            outcome: "approved".into(),
        };
        assert_eq!(state, recorded);
        assert_eq!((w.asked(), w.got().len()), (1, 1));
    }

    #[tokio::test]
    async fn what_the_forum_refused_for_good_may_be_decided_anew() {
        let (w, results, id) = waiting_world().await;
        let shown = shown(&w, &results).await;
        let no = SendAttempt::Refused("blocked: rationale_required".into());
        *w.stand.answers.lock().unwrap() = vec![no].into();
        let state = results.decide(&w.device, &id, approve(&shown)).await;
        assert_eq!(code(&state), "forum_refused");
        let mut better = approve(&shown);
        better.reasoning = "read, compared with the sources, and right".into();
        let state = results.decide(&w.device, &id, better).await;
        assert!(matches!(state, SignerDecisionState::Recorded { .. }));
        assert_eq!((w.asked(), w.got().len()), (2, 2));
    }

    #[tokio::test]
    async fn without_the_persons_exact_signature_nothing_is_decided() {
        for (behaviour, why) in [
            (Behaviour::Decline, "signer_refused"),
            (Behaviour::Silent, "signer_timed_out"),
            (Behaviour::AlterContent, "signer_altered_event"),
            (Behaviour::AlterTags, "signer_altered_event"),
            (Behaviour::OtherKey, "signer_altered_event"),
        ] {
            let (w, results, id) = waiting_world().await;
            let shown = shown(&w, &results).await;
            w.phone.0.set(behaviour);
            let state = results.decide(&w.device, &id, approve(&shown)).await;
            assert_eq!(code(&state), why, "{behaviour:?}");
            assert!(w.got().is_empty(), "{behaviour:?}");
            assert_eq!(results.waiting(&w.device).await.unwrap().len(), 1);
        }
    }

    #[tokio::test]
    async fn two_presses_are_one_decision() {
        let (w, results, id) = waiting_world().await;
        let shown = shown(&w, &results).await;
        let press = || results.decide(&w.device, &id, approve(&shown));
        let (one, two) = tokio::join!(press(), press());
        assert!(matches!(one, SignerDecisionState::Recorded { .. }));
        assert_eq!(code(&two), "decision_under_way");
        assert_eq!((w.asked(), w.got().len()), (1, 1));
    }

    #[tokio::test]
    async fn nobody_decides_on_their_own_request() {
        let (w, results, _) = waiting_world().await;
        w.stand.agents.lock().unwrap().insert(hex(&w.human), true);
        let [_, own] = result(&w, &w.human, "one", "the garden notes").await;
        w.stand.held.lock().unwrap().push(own.clone());
        let state = results.decide(&w.device, &own.id, reject()).await;
        assert_eq!(code(&state), "own_request");
        assert_eq!((w.asked(), w.got().len()), (0, 0));
    }

    /// Over real sockets: the relay and the forum's API on loopback.
    #[tokio::test]
    async fn through_the_relay_and_the_api_of_the_forum() {
        let (w, _, id) = waiting_world().await;
        let mut events = w.stand.held.lock().unwrap().clone();
        events.push(w.stand.board.lock().unwrap().clone().unwrap());
        let relay = Arc::new(Mutex::new(ForumRelay {
            events: events
                .iter()
                .map(|e| Event::from_json(serde_json::to_string(e).unwrap()).unwrap())
                .collect(),
        }));
        let (url, asked, _) = ws_relay_shared(relay.clone(), None).await;
        let api = serve_api(Arc::new(Mutex::new(Api {
            admins: [hex(&w.admin), hex(&w.human)].into(),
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
        let results = ForumResults::new(&address, Arc::new(forum), w.signer.clone()).unwrap();
        let shown = shown(&w, &results).await;
        // Only what concerns the results is asked for.
        let asked = asked.lock().unwrap().clone();
        for (kind, tag, value) in [
            (31402, "#k", "30302"),
            (31403, "#e", &id),
            (30302, "#a", &address),
            (30302, "#d", "one"),
        ] {
            let filter = asked.iter().find(|f| f["kinds"][0] == kind).unwrap();
            assert_eq!(filter[tag], serde_json::json!([value]), "{kind}");
        }
        let state = results.decide(&w.device, &id, approve(&shown)).await;
        assert!(
            matches!(&state, SignerDecisionState::Recorded { .. }),
            "{state:?}"
        );
        // The relay's record is what is read back.
        assert_eq!(results.waiting(&w.device).await.unwrap(), []);
        let stored = relay.lock().unwrap();
        assert_eq!(stored.events.last().unwrap().pubkey.to_hex(), hex(&w.human));
    }
}
