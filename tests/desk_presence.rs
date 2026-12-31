//! People at a desk and people in headsets who share a room (ADR-2260): who is told what.
//!
//! The headsets here are real sockets on a real server, signing in as today's do. The desks go
//! through the same [`DeskLink`] a `/wss` session holds, with its socket replaced by a list of
//! what would have been sent. Who may enter is decided from a real role store, and who may see a
//! node from the graph's own [`NodeVisibility`] rule.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use actix::prelude::*;
use actix_web::{web, App, HttpServer};
use futures::{SinkExt, StreamExt};
use secp256k1::Keypair;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message as Frame;
use visionclaw_domain::utils::visibility_filter::NodeVisibility;
use visionclaw_server::actors::messages::SendToClientText;
use visionclaw_server::actors::presence_actor::{
    BroadcastFrame, JoinDesk, JoinRoom, LeaveDesk, PresenceActor, RoomEventEnvelope, RoomView,
    SessionReplaced, SetParticipantState,
};
use visionclaw_server::handlers::presence_handler::{
    new_room_registry, new_seen_nonce_cache, ws_presence, PresenceHandlerState,
};
use visionclaw_server::handlers::socket_flow_handler::desk_seat::DeskLink;
use visionclaw_server::models::rbac::UserRole;
use visionclaw_server::services::node_sight::{NodeSight, Sight};
use visionclaw_server::services::nostr_identity_verifier::NostrIdentityVerifier;
use visionclaw_server::services::question_sight::{QuestionAccess, QuestionLook, QuestionSight};
use visionclaw_server::services::role_store::RoleStore;
use visionclaw_server::services::room_admission::{ConfiguredRoomAdmission, PresenceRoomSettings};
use visionclaw_xr_presence::ports::{AdmissionFuture, RoomAdmission};
use visionclaw_xr_presence::{AvatarMetadata, Did, ParticipantState, RoomId, Surface};

mod presence_client;
use presence_client::{ending, enter, key, pubkey, Entry, Socket, DEMO_ROOM};

/// Longer than it takes a change to reach everybody it is meant for.
const SETTLED: Duration = Duration::from_millis(700);

/// What the graph says about each node, for a test to change.
#[derive(Clone, Default)]
struct Graph(Arc<Mutex<HashMap<u32, NodeVisibility>>>, Arc<AtomicBool>);

impl Graph {
    fn set(&self, node: NodeVisibility) {
        self.0.lock().unwrap().insert(node.wire_id, node);
    }

    /// Answer no more.
    fn hang(&self) {
        self.1.store(true, Ordering::SeqCst);
    }
}

impl NodeSight for Graph {
    fn look(&self, nodes: HashSet<u32>) -> Pin<Box<dyn Future<Output = Sight> + Send + '_>> {
        if self.1.load(Ordering::SeqCst) {
            return Box::pin(std::future::pending());
        }
        let mut known = self.0.lock().unwrap().clone();
        known.retain(|id, _| nodes.contains(id));
        Box::pin(std::future::ready(known))
    }
}

/// Who may be told of which question, for a test to change. The rule of the real one is tested in
/// `candidate_routes.rs`.
#[derive(Clone)]
struct Questions(
    Arc<Mutex<QuestionAccess>>,
    Arc<Mutex<Vec<QuestionLook>>>,
    /// How long an answer takes.
    Duration,
);

impl Default for Questions {
    fn default() -> Self {
        Self(Arc::default(), Arc::default(), ANSWERS_AFTER)
    }
}

impl Questions {
    fn allow(&self, key: &Keypair, question: &str) {
        self.0.lock().unwrap().allow(&pubkey(key), question);
    }
}

/// How long the store takes to answer: some of a round, so that an answer never comes with one.
const ANSWERS_AFTER: Duration = Duration::from_millis(50);

impl QuestionSight for Questions {
    fn look(
        self: Arc<Self>,
        asked: QuestionLook,
    ) -> Pin<Box<dyn Future<Output = QuestionAccess> + Send>> {
        self.1.lock().unwrap().push(asked);
        Box::pin(async move {
            tokio::time::sleep(self.2).await;
            self.0.lock().unwrap().clone()
        })
    }
}

struct World {
    questions: Questions,
    rooms: web::Data<PresenceHandlerState>,
    roles: Arc<RoleStore>,
    roles_db: Arc<tokio_rusqlite::Connection>,
    graph: Graph,
    url: String,
}

impl World {
    async fn new() -> Self {
        Self::holding(None).await
    }

    async fn holding(max_members: Option<&str>) -> Self {
        Self::with(PresenceRoomSettings::from_values(max_members, None, None)).await
    }

    async fn with(settings: PresenceRoomSettings) -> Self {
        let roles_db = Arc::new(tokio_rusqlite::Connection::open_in_memory().await.unwrap());
        let roles = Arc::new(RoleStore::new(roles_db.clone()).await.unwrap());
        let graph = Graph::default();
        let questions = Questions::default();
        let rooms = web::Data::new(PresenceHandlerState {
            registry: new_room_registry(),
            identity_verifier: Arc::new(NostrIdentityVerifier::new()),
            seen_nonces: new_seen_nonce_cache(),
            max_members_per_room: settings.max_members_per_room,
            admission: Arc::new(ConfiguredRoomAdmission::new(settings, Some(roles.clone()))),
            node_sight: Arc::new(graph.clone()),
            question_sight: Some(Arc::new(questions.clone())),
        });
        let state = rooms.clone();
        let server = HttpServer::new(move || {
            App::new()
                .app_data(state.clone())
                .route("/ws/presence", web::get().to(ws_presence))
        })
        .workers(1)
        .bind("127.0.0.1:0")
        .unwrap();
        let url = format!("ws://{}/ws/presence", server.addrs()[0]);
        actix_web::rt::spawn(server.run());
        Self {
            questions,
            rooms,
            roles,
            roles_db,
            graph,
            url,
        }
    }

    /// Somebody this server knows.
    async fn person(&self) -> Keypair {
        let key = key();
        self.roles
            .set(&pubkey(&key), UserRole::Viewer, None)
            .await
            .unwrap();
        key
    }

    async fn desk(&self, key: &Keypair) -> Desk {
        let mut desk = Desk::signed_in(self, &pubkey(key));
        desk.ask("roomJoin", json!({ "room": DEMO_ROOM, "name": "Ada" }));
        desk.settle().await;
        assert_eq!(desk.kinds()[0], "roomJoined", "{:?}", desk.said());
        desk
    }

    async fn headset(&self, key: &Keypair) -> Headset {
        let entry = enter(&self.url, DEMO_ROOM, key).await;
        let Entry::Joined(socket, _) = entry else {
            panic!("may enter: {entry:?}")
        };
        Headset(socket)
    }
}

/// Stands in for the `/wss` session: keeps what it would have sent.
struct Browser(Arc<Mutex<Vec<String>>>);

impl Actor for Browser {
    type Context = Context<Self>;
}

impl Handler<SendToClientText> for Browser {
    type Result = ();
    fn handle(&mut self, msg: SendToClientText, _: &mut Self::Context) {
        self.0.lock().unwrap().push(msg.0);
    }
}

#[derive(Message)]
#[rtype(result = "()")]
struct Crash;

impl Handler<Crash> for Browser {
    type Result = ();
    fn handle(&mut self, _: Crash, ctx: &mut Self::Context) {
        ctx.stop();
    }
}

struct Desk {
    link: DeskLink,
    browser: Addr<Browser>,
    said: Arc<Mutex<Vec<String>>>,
}

impl Desk {
    fn signed_in(world: &World, pubkey: &str) -> Self {
        let mut desk = Self::signed_out(world);
        desk.link.signed_in_as(Some(pubkey));
        desk
    }

    fn signed_out(world: &World) -> Self {
        let said = Arc::new(Mutex::new(Vec::new()));
        Self {
            link: DeskLink::new(Some(world.rooms.clone())),
            browser: Browser(said.clone()).start(),
            said,
        }
    }

    fn ask(&mut self, kind: &str, data: Value) {
        let frame = json!({ "type": kind, "data": data });
        let socket = self.browser.clone().recipient();
        assert!(self.link.handle(kind, &frame, socket));
    }

    async fn settle(&self) {
        tokio::time::sleep(SETTLED).await;
    }

    fn said(&self) -> Vec<Value> {
        let read = |text: &String| serde_json::from_str(text).unwrap();
        self.raw().iter().map(read).collect()
    }

    /// The frames as they go out.
    fn raw(&self) -> Vec<String> {
        self.said.lock().unwrap().clone()
    }

    fn kinds(&self) -> Vec<String> {
        let kind = |frame: &Value| frame["type"].as_str().unwrap().to_owned();
        self.said().iter().map(kind).collect()
    }

    /// The others in the room, as this desk was last told.
    fn others(&self) -> Vec<Value> {
        self.last("roomParticipants", "participants")
    }

    fn last(&self, kind: &str, field: &str) -> Vec<Value> {
        let said = self.said();
        let frame = said.iter().rev().find(|frame| frame["type"] == kind);
        frame.map_or_else(Vec::new, |frame| {
            frame["data"][field].as_array().unwrap().clone()
        })
    }
}

/// A headset that knows of `participants`.
struct Headset(Box<Socket>);

impl Headset {
    async fn say(&mut self, frame: Value) {
        self.0.send(Frame::Text(frame.to_string())).await.unwrap();
    }

    /// The texts that arrive until none has for a while.
    async fn hear(&mut self) -> Vec<Value> {
        let mut heard = Vec::new();
        let end = tokio::time::Instant::now() + SETTLED;
        while let Ok(frame) = tokio::time::timeout_at(end, self.0.next()).await {
            if let Frame::Text(text) = frame.expect("still connected").unwrap() {
                heard.push(serde_json::from_str(&text).unwrap());
            }
        }
        heard
    }
}

fn did(key: &Keypair) -> String {
    format!("did:nostr:{}", pubkey(key))
}

/// Somebody at a desk and somebody in a headset see each other, and where each one points.
#[actix_web::test]
async fn a_desk_and_a_headset_see_each_other() {
    let world = World::new().await;
    world.graph.set(NodeVisibility::public(7));
    world.graph.set(NodeVisibility::public(8));
    let (ada, bob) = (world.person().await, world.person().await);
    let mut desk = world.desk(&ada).await;
    let mut headset = world.headset(&bob).await;

    let heard = headset.hear().await;
    assert_eq!(
        heard,
        [json!({
            "type": "participants",
            "participants": [{ "did": did(&ada), "name": "Ada", "surface": "desk" }],
        })]
    );
    headset
        .say(json!({ "type": "participant_state", "selected": 8, "held": [8], "head": [1.0, 2.0, 3.0] }))
        .await;
    desk.ask("roomState", json!({ "selected": 7 }));

    let heard = headset.hear().await;
    assert_eq!(heard.last().unwrap()["participants"][0]["selected"], 7);
    assert_eq!(
        desk.others(),
        [json!({
            "did": did(&bob), "name": "visitor", "surface": "headset", "selected": 8, "held": [8],
        })]
    );
    assert_eq!(
        desk.last("roomHeads", "heads"),
        [json!({ "did": did(&bob), "position": [1.0, 2.0, 3.0] })]
    );
}

/// A private node is named to its owner only, and nobody else can tell that anything was
/// selected: they are not sent a single frame about it.
#[actix_web::test]
async fn a_selection_is_named_only_to_those_who_may_see_the_node() {
    let world = World::new().await;
    let (ada, bob) = (world.person().await, world.person().await);
    let private = NodeVisibility::private_owned_by(5, pubkey(&ada));
    world.graph.set(private.clone());
    let mut desk = world.desk(&ada).await;
    let mut own_headset = world.headset(&ada).await;
    let onlooker = world.desk(&bob).await;
    own_headset.hear().await;
    own_headset
        .say(json!({ "type": "participant_state" }))
        .await;
    own_headset.hear().await;
    let before = onlooker.said();

    desk.ask("roomState", json!({ "selected": 5, "held": [5] }));
    let heard = own_headset.hear().await;
    let mine = heard.last().expect("her own headset is told");
    assert!(mine["participants"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["surface"] == "desk" && p["selected"] == 5));
    onlooker.settle().await;
    assert_eq!(onlooker.said(), before);

    // Made public, it is named; made private again, it is taken back though nobody moved.
    let names_it = |desk: &Desk| desk.others().iter().any(|p| p["selected"] == 5);
    world.graph.set(NodeVisibility::public(5));
    tokio::time::sleep(Duration::from_millis(1600)).await;
    assert!(names_it(&onlooker), "{:?}", onlooker.others());
    world.graph.set(private);
    tokio::time::sleep(Duration::from_millis(1600)).await;
    assert!(!names_it(&onlooker), "{:?}", onlooker.others());
}

const QUESTION: &str = "urn:visionclaw:candidate:sha256-12-0123456789ab";
const OTHER_QUESTION: &str = "urn:visionclaw:candidate:sha256-12-ba9876543210";

/// T29. A question that somebody shows the room is named to those who may see it, at a desk and in
/// a headset, until it is taken back, its holder leaves or they may not see it any more.
#[actix_web::test]
async fn an_open_question_is_named_to_those_who_may_see_it_until_it_is_taken_back() {
    let world = World::new().await;
    let (ada, bob, eve) = (
        world.person().await,
        world.person().await,
        world.person().await,
    );
    for key in [&ada, &bob, &eve] {
        world.questions.allow(key, QUESTION);
    }
    let mut desk = world.desk(&ada).await;
    let mut headset = world.headset(&bob).await;
    let onlooker = world.desk(&eve).await;
    headset.hear().await;
    headset.say(json!({ "type": "participant_state" })).await;
    headset.hear().await;
    let named = |desk: &Desk| {
        let others = desk.others();
        let shown = others.iter().filter_map(|p| p["candidate"].as_str());
        shown.map(str::to_owned).collect::<Vec<_>>()
    };

    desk.ask("roomState", json!({ "candidate": QUESTION }));
    let heard = headset.hear().await;
    let list = heard.last().unwrap()["participants"].clone();
    let list = list.as_array().unwrap();
    assert!(list.iter().any(|p| p["candidate"] == QUESTION), "{list:?}");
    assert_eq!(named(&onlooker), [QUESTION]);

    // Taken back.
    desk.ask("roomState", json!({}));
    onlooker.settle().await;
    assert!(named(&onlooker).is_empty());

    // From a headset to a desk. It says so once more with where its hand is, and leaves.
    headset
        .say(json!({ "type": "participant_state", "candidate": QUESTION }))
        .await;
    onlooker.settle().await;
    assert_eq!(named(&onlooker), [QUESTION]);
    drop(headset);
    tokio::time::sleep(Duration::from_millis(1600)).await;
    assert!(named(&onlooker).is_empty());

    // Nobody may see it any more, so it is taken back though nobody did anything.
    desk.ask("roomState", json!({ "candidate": QUESTION }));
    onlooker.settle().await;
    assert_eq!(named(&onlooker), [QUESTION]);
    world.questions.0.lock().unwrap().clear();
    tokio::time::sleep(Duration::from_millis(1600)).await;
    assert!(named(&onlooker).is_empty());

    // Coming back does not bring it back.
    for key in [&ada, &eve] {
        world.questions.allow(key, QUESTION);
    }
    desk.ask("roomLeave", json!({}));
    desk.settle().await;
    desk.ask("roomJoin", json!({ "room": DEMO_ROOM, "name": "Ada" }));
    onlooker.settle().await;
    assert_eq!(onlooker.others().len(), 1);
    assert!(named(&onlooker).is_empty());
}

/// T29. Whoever may not see the question gets the same frames, byte for byte, as they do when the
/// same things happen without one. So do they if it is the holder who may not see it.
#[actix_web::test]
async fn whoever_may_not_see_a_question_gets_the_frames_of_a_room_without_one() {
    let (ada, bob, eve, dan) = (key(), key(), key(), key());
    let run = async |holder_may: bool, shows: bool| {
        let world = World::new().await;
        world.graph.set(NodeVisibility::public(7));
        for person in [&ada, &bob, &eve, &dan] {
            let person = pubkey(person);
            world
                .roles
                .set(&person, UserRole::Viewer, None)
                .await
                .unwrap();
        }
        world.questions.allow(&eve, QUESTION);
        if holder_may {
            world.questions.allow(&ada, QUESTION);
        }
        let mut desk = world.desk(&ada).await;
        let outsider = world.desk(&bob).await;
        let editor = world.desk(&eve).await;
        let mut headset = world.headset(&dan).await;
        headset.say(json!({ "type": "participant_state" })).await;
        let steps = [
            json!({}),
            json!({ "candidate": QUESTION }),
            // What a client must not send, and what does not go on.
            json!({ "candidate": QUESTION, "verdict": "planted-canary", "revealed": true }),
            json!({ "candidate": QUESTION, "selected": 7 }),
            json!({ "candidate": OTHER_QUESTION, "selected": 7 }),
            json!({ "selected": 7 }),
        ];
        for mut state in steps {
            if !shows {
                state.as_object_mut().unwrap().remove("candidate");
            }
            desk.ask("roomState", state);
            desk.settle().await;
        }
        let mut heard = Vec::new();
        let end = tokio::time::Instant::now() + SETTLED;
        while let Ok(frame) = tokio::time::timeout_at(end, headset.0.next()).await {
            if let Frame::Text(text) = frame.expect("still connected").unwrap() {
                heard.push(text.to_string());
            }
        }
        (outsider.raw(), heard, editor.raw())
    };

    let without = run(true, false).await;
    let with = run(true, true).await;
    assert_eq!(with.0, without.0, "at a desk");
    assert_eq!(with.1, without.1, "in a headset");
    assert!(!with.0.is_empty() && !with.1.is_empty());
    assert_ne!(with.2, without.2, "it was there to be told");
    let told = with.2.concat();
    assert!(
        told.contains(QUESTION) && !told.contains(OTHER_QUESTION),
        "{told}"
    );
    assert!(!told.contains("planted-canary"), "{told}");

    let guessed = run(false, true).await;
    assert_eq!(guessed.0, without.0);
    assert_eq!(guessed.1, without.1);
    assert_eq!(
        guessed.2, without.2,
        "nobody is told what the holder may not see"
    );
}

/// Nor can somebody point at a node they cannot see themself, or one that does not exist.
#[actix_web::test]
async fn a_guessed_node_is_named_to_nobody() {
    let world = World::new().await;
    let (ada, bob) = (world.person().await, world.person().await);
    world
        .graph
        .set(NodeVisibility::private_owned_by(5, pubkey(&bob)));
    let mut desk = world.desk(&ada).await;
    let owner = world.desk(&bob).await;
    for node in [5, 6] {
        desk.ask("roomState", json!({ "selected": node, "held": [node] }));
        owner.settle().await;
        let others = owner.others();
        assert_eq!(others.len(), 1);
        assert_eq!(others[0].get("selected"), None, "{others:?}");
        assert_eq!(others[0].get("held"), None, "{others:?}");
    }
}

/// A stranger, a signed-out visitor and one who only claims a key hear one word, the same for a
/// room with people in it as for an empty one, and leave no trace.
#[actix_web::test]
async fn somebody_who_is_not_admitted_learns_nothing() {
    let world = World::new().await;
    let ada = world.person().await;
    let refusal = [json!({ "type": "roomRefused", "data": { "reason": "not_admitted" } })];
    let empty_room = "urn:visionclaw:room:sha256-12-aaaaaaaaaaaa";
    let inside = world.desk(&ada).await;
    let before = inside.said();
    for room in [DEMO_ROOM, empty_room] {
        let mut stranger = Desk::signed_in(&world, &pubkey(&key()));
        let mut visitor = Desk::signed_out(&world);
        for desk in [&mut stranger, &mut visitor] {
            // Naming a member in the frame does not help.
            desk.ask(
                "roomJoin",
                json!({ "room": room, "did": did(&ada), "pubkey": pubkey(&ada) }),
            );
            desk.ask("roomState", json!({ "selected": 1 }));
            desk.settle().await;
            assert_eq!(desk.said(), refusal);
        }
    }
    assert_eq!(inside.said(), before, "nobody inside was told of them");
    assert!(!world.rooms.registry.contains_key(empty_room));
}

/// Whoever loses their role loses their seat, and the others lose sight of them.
#[actix_web::test]
async fn a_desk_that_is_no_longer_admitted_is_put_out() {
    let world = World::new().await;
    world.graph.set(NodeVisibility::public(7));
    let (ada, bob) = (world.person().await, world.person().await);
    let mut desk = world.desk(&ada).await;
    let onlooker = world.desk(&bob).await;
    desk.ask("roomState", json!({ "selected": 7 }));
    onlooker.settle().await;
    assert_eq!(onlooker.others()[0]["selected"], 7);

    let gone = pubkey(&ada);
    world
        .roles_db
        .call(move |c| c.execute("DELETE FROM user_roles WHERE pubkey = ?1", [gone]))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(1800)).await;
    let last = desk.said().pop().unwrap();
    assert_eq!(last["type"], "roomLeft");
    assert_eq!(last["data"]["reason"], "not_admitted");
    assert!(onlooker.others().is_empty());
}

/// The list of a private room that cannot be read lets no desk in, and one that stays unreadable
/// empties the room of those already there.
#[actix_web::test]
async fn a_list_that_cannot_be_read_seats_no_desk_and_in_the_end_keeps_none() {
    const PRIVATE: &str = "urn:visionclaw:room:sha256-12-0123456789ab";
    let ada = key();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("rooms.json");
    let list = format!(r#"{{ "{PRIVATE}": ["did:nostr:{}"] }}"#, pubkey(&ada));
    std::fs::write(&file, list).unwrap();
    let world = World::with(PresenceRoomSettings::from_values(
        None,
        Some(PRIVATE),
        file.to_str(),
    ))
    .await;

    let mut desk = Desk::signed_in(&world, &pubkey(&ada));
    desk.ask("roomJoin", json!({ "room": PRIVATE, "name": "Ada" }));
    desk.settle().await;
    assert_eq!(desk.kinds()[0], "roomJoined", "{:?}", desk.said());

    std::fs::remove_file(&file).unwrap();
    let mut late = Desk::signed_in(&world, &pubkey(&ada));
    late.ask("roomJoin", json!({ "room": PRIVATE, "name": "Ada" }));
    late.settle().await;
    assert_eq!(late.kinds(), ["roomRefused"], "{:?}", late.said());
    assert_eq!(late.said()[0]["data"], json!({ "reason": "not_admitted" }));

    // Five looks a second apart, and some room for a loaded machine.
    tokio::time::sleep(Duration::from_secs(8)).await;
    let last = desk.said().pop().unwrap();
    assert_eq!(last["type"], "roomLeft", "it stays away");
    assert_eq!(last["data"]["reason"], "not_admitted");
}

/// What a room tells a desk, as it arrives.
struct Watcher(Arc<Mutex<Vec<RoomView>>>);

impl Actor for Watcher {
    type Context = Context<Self>;
}

impl Handler<RoomView> for Watcher {
    type Result = ();

    fn handle(&mut self, view: RoomView, _: &mut Self::Context) {
        self.0.lock().unwrap().push(view);
    }
}

/// The connection ends without a word to the room.
#[derive(Message)]
#[rtype(result = "()")]
struct Gone;

impl Handler<Gone> for Watcher {
    type Result = ();
    fn handle(&mut self, _: Gone, ctx: &mut Self::Context) {
        ctx.stop();
    }
}

/// A headset in the room hears these too, and here nothing is done with them.
impl Handler<BroadcastFrame> for Watcher {
    type Result = ();
    fn handle(&mut self, _: BroadcastFrame, _: &mut Self::Context) {}
}

impl Handler<RoomEventEnvelope> for Watcher {
    type Result = ();
    fn handle(&mut self, _: RoomEventEnvelope, _: &mut Self::Context) {}
}

impl Handler<SessionReplaced> for Watcher {
    type Result = ();
    fn handle(&mut self, _: SessionReplaced, _: &mut Self::Context) {}
}

/// Only the present headset of a key says where its head is, and a desk has no head at all.
#[actix_web::test]
async fn only_the_present_headset_places_a_head() {
    let room = PresenceActor::new(RoomId::parse(DEMO_ROOM).unwrap()).start();
    let did = |key: &Keypair| Did::parse(format!("did:nostr:{}", pubkey(key))).unwrap();
    let (ada, bob) = (did(&key()), did(&key()));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let onlooker = Watcher(seen.clone()).start().recipient();
    let sit = async |did: &Did, receiver: Recipient<RoomView>| {
        let desk = JoinDesk {
            did: did.clone(),
            name: "Ada".into(),
            receiver,
        };
        room.send(desk).await.unwrap().unwrap()
    };
    sit(&bob, onlooker).await;
    let desk = sit(&ada, Watcher(Arc::default()).start().recipient()).await;
    let headset = async || {
        let link = Watcher(Arc::default()).start();
        let join = JoinRoom {
            did: ada.clone(),
            metadata: AvatarMetadata {
                did: ada.clone(),
                display_name: "Ada".into(),
                model_uri: None,
            },
            frame_recipient: link.clone().recipient(),
            event_recipient: link.clone().recipient(),
            replaced_recipient: link.recipient(),
        };
        room.send(join).await.unwrap().unwrap().session
    };
    let older = headset().await;
    let newer = headset().await;
    let says = |surface, session| SetParticipantState {
        did: ada.clone(),
        surface,
        session,
        state: ParticipantState {
            head: Some([1.0, 2.0, 3.0]),
            ..Default::default()
        },
    };
    let heads = || {
        let views = seen.lock().unwrap();
        let last = views.iter().rev().find_map(|view| match view {
            RoomView::Heads(heads) => Some(heads.len()),
            _ => None,
        });
        last.unwrap_or_default()
    };

    room.send(says(Surface::Desk, desk)).await.unwrap();
    room.send(says(Surface::Headset, older)).await.unwrap();
    tokio::time::sleep(SETTLED).await;
    assert_eq!(heads(), 0);
    room.send(says(Surface::Headset, newer)).await.unwrap();
    tokio::time::sleep(SETTLED).await;
    assert_eq!(heads(), 1);
}

/// A desk that has been replaced may still have messages on their way. The room takes none of them
/// for the newer one's.
#[actix_web::test]
async fn an_older_desks_late_words_are_not_the_newer_ones() {
    let graph = Graph::default();
    graph.set(NodeVisibility::public(7));
    let room = PresenceActor::new(RoomId::parse(DEMO_ROOM).unwrap())
        .with_node_sight(Arc::new(graph))
        .start();
    let sit = async |did: &Did| {
        let said = Arc::new(Mutex::new(Vec::new()));
        let link = Watcher(said.clone()).start();
        let session = room
            .send(JoinDesk {
                did: did.clone(),
                name: "Ada".into(),
                receiver: link.clone().recipient(),
            })
            .await
            .unwrap()
            .unwrap();
        (session, said, link)
    };
    let did = |key: &Keypair| Did::parse(format!("did:nostr:{}", pubkey(key))).unwrap();
    let (ada, bob) = (did(&key()), did(&key()));
    let (older, _, _) = sit(&ada).await;
    let (_, seen, _onlooker) = sit(&bob).await;
    let (newer, _, link) = sit(&ada).await;
    let ada_as_seen = || {
        let views = seen.lock().unwrap();
        let last = views.iter().rev().find_map(|view| match view {
            RoomView::Participants(people) => Some(people.clone()),
            _ => None,
        });
        last.unwrap_or_default()
    };
    let points = |session| SetParticipantState {
        did: ada.clone(),
        surface: Surface::Desk,
        session,
        state: ParticipantState {
            selected: Some(7),
            ..Default::default()
        },
    };

    room.send(points(older)).await.unwrap();
    room.send(LeaveDesk {
        did: ada.clone(),
        session: older,
    })
    .await
    .unwrap();
    tokio::time::sleep(SETTLED).await;
    assert_eq!(ada_as_seen().len(), 1, "still in the room");
    assert_eq!(ada_as_seen()[0].selected, None);

    room.send(points(newer)).await.unwrap();
    tokio::time::sleep(SETTLED).await;
    assert_eq!(ada_as_seen()[0].selected, Some(7));

    link.send(Gone).await.unwrap();
    tokio::time::sleep(SETTLED).await;
    assert!(ada_as_seen().is_empty(), "nobody is left at that desk");
}

/// Before joining and after leaving nothing is passed on; leaving takes the marks away at once.
#[actix_web::test]
async fn a_selection_is_shared_only_between_joining_and_leaving() {
    let world = World::new().await;
    world.graph.set(NodeVisibility::public(7));
    let (ada, bob) = (world.person().await, world.person().await);
    let onlooker = world.desk(&bob).await;
    let mut desk = Desk::signed_in(&world, &pubkey(&ada));
    desk.ask("roomState", json!({ "selected": 7 }));
    onlooker.settle().await;
    assert!(onlooker.others().is_empty());

    desk.ask("roomJoin", json!({ "room": DEMO_ROOM }));
    desk.settle().await;
    let others = onlooker.others();
    assert_eq!(others.len(), 1);
    assert_eq!(others[0].get("selected"), None, "said before joining");
    desk.ask("roomState", json!({ "selected": 7 }));
    onlooker.settle().await;
    assert_eq!(onlooker.others()[0]["selected"], 7);

    desk.ask("roomLeave", json!({}));
    desk.ask("roomState", json!({ "selected": 7 }));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(onlooker.others().is_empty());
    let heard = desk.said().len();
    onlooker.settle().await;
    assert!(onlooker.others().is_empty());
    assert_eq!(desk.kinds().last().unwrap(), "roomLeft");
    assert_eq!(desk.said().len(), heard, "a leaver hears no more");
}

/// A connection that ends without a goodbye clears its marks too, at a desk and in a headset.
#[actix_web::test]
async fn a_dropped_connection_clears_its_marks() {
    let world = World::new().await;
    world.graph.set(NodeVisibility::public(7));
    let (ada, bob, eve) = (
        world.person().await,
        world.person().await,
        world.person().await,
    );
    let onlooker = world.desk(&eve).await;
    let mut desk = world.desk(&ada).await;
    let mut headset = world.headset(&bob).await;
    desk.ask("roomState", json!({ "held": [7] }));
    headset
        .say(json!({ "type": "participant_state", "selected": 7, "head": [0.0, 0.0, 0.0] }))
        .await;
    onlooker.settle().await;
    assert_eq!(onlooker.others().len(), 2);
    assert_eq!(onlooker.last("roomHeads", "heads").len(), 1);

    drop(headset);
    desk.browser.do_send(Crash);
    tokio::time::sleep(Duration::from_millis(1600)).await;
    assert!(onlooker.others().is_empty(), "{:?}", onlooker.others());
    assert!(onlooker.last("roomHeads", "heads").is_empty());
}

/// What today's released headset understands of a room's texts, copied from
/// `xr-client/rust/src/presence.rs` at 82e88b6c4. It logs a text it cannot read and carries on.
#[derive(serde::Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[allow(dead_code)]
enum OldHeadsetReads {
    Challenge { nonce: String, ts: u64 },
    Joined { room_id: String, avatar_id: String },
    AvatarJoined { avatar_id: String, did: String },
    AvatarLeft { avatar_id: String, did: String },
}

/// Today's headset in a room with desks: it signs in as before, gets one text it does not know,
/// and is left alone after that. It is told of headsets only, as it always was.
#[actix_web::test]
async fn an_old_headset_is_not_disturbed_by_people_at_desks() {
    let world = World::new().await;
    world.graph.set(NodeVisibility::public(7));
    world.graph.set(NodeVisibility::public(8));
    let (ada, bob, eve) = (
        world.person().await,
        world.person().await,
        world.person().await,
    );
    let mut old = world.headset(&bob).await;
    let mut desk = world.desk(&ada).await;
    for node in [7, 8, 7] {
        desk.ask("roomState", json!({ "selected": node }));
        desk.settle().await;
    }
    let peer = world.headset(&eve).await;
    drop(peer);
    tokio::time::sleep(SETTLED).await;
    let heard = old.hear().await;
    let (known, unknown): (Vec<_>, Vec<_>) = heard
        .iter()
        .partition(|text| OldHeadsetReads::deserialize(*text).is_ok());
    let kinds: Vec<_> = known.iter().map(|text| &text["type"]).collect();
    assert_eq!(kinds, ["avatar_joined", "avatar_left"]);
    assert_eq!(known[0]["did"], did(&eve));
    assert_eq!(unknown.len(), 1, "{unknown:?}");
    assert_eq!(ending(&mut old.0, 2).await, None, "and it is still there");
    // The desk sees it by the name it signed in with.
    assert_eq!(desk.others()[0]["did"], did(&bob));
    assert_eq!(desk.others()[0]["surface"], "headset");
}

/// Any text a member may not send still ends the session, as before.
#[actix_web::test]
async fn a_second_sign_in_still_ends_the_session() {
    let world = World::new().await;
    let mut headset = world.headset(&world.person().await).await;
    headset.say(json!({ "type": "auth" })).await;
    assert_eq!(ending(&mut headset.0, 2).await, Some(4400));
}

/// People at desks take places, and somebody with a desk and a headset takes one.
#[actix_web::test]
async fn a_full_room_counts_people_not_connections() {
    let world = World::holding(Some("2")).await;
    let (ada, bob, late) = (
        world.person().await,
        world.person().await,
        world.person().await,
    );
    let _desk = world.desk(&ada).await;
    let _own_headset = world.headset(&ada).await;
    let mut other = world.desk(&bob).await;

    let entry = enter(&world.url, DEMO_ROOM, &late).await;
    assert_eq!(entry.close_code(), Some(4409), "{entry:?}");
    let mut refused = Desk::signed_in(&world, &pubkey(&late));
    refused.ask("roomJoin", json!({ "room": DEMO_ROOM }));
    refused.settle().await;
    assert_eq!(
        refused.said(),
        [json!({ "type": "roomRefused", "data": { "reason": "room_full" } })]
    );
    other.ask("roomLeave", json!({}));
    other.settle().await;
    refused.ask("roomJoin", json!({ "room": DEMO_ROOM }));
    refused.settle().await;
    assert!(refused.kinds().contains(&"roomJoined".to_owned()));
}

/// The newest desk of a key has its seat, and a socket that changes hands gives its seat up.
#[actix_web::test]
async fn a_seat_belongs_to_one_key_and_its_newest_desk() {
    let world = World::new().await;
    let (ada, bob) = (world.person().await, world.person().await);
    let first = world.desk(&ada).await;
    let mut second = world.desk(&ada).await;
    let last = first.said().pop().unwrap();
    assert_eq!(last["data"]["reason"], "replaced");
    second.settle().await;
    assert!(second.others().is_empty(), "{:?}", second.others());

    second.link.signed_in_as(Some(&pubkey(&ada)));
    second.settle().await;
    assert_ne!(second.kinds().last().unwrap(), "roomLeft", "the same key");
    second.link.signed_in_as(Some(&pubkey(&bob)));
    second.settle().await;
    let last = second.said().pop().unwrap();
    assert_eq!(last["data"]["reason"], "signed_out");
}

/// A join that is refused leaves the asker out of every room: their browser shows them out, and
/// sends nothing more, so a seat left behind would go on showing what they last pointed at.
#[actix_web::test]
async fn a_refused_join_leaves_no_seat_behind() {
    let world = World::new().await;
    world.graph.set(NodeVisibility::public(7));
    let (ada, bob) = (world.person().await, world.person().await);
    let onlooker = world.desk(&bob).await;
    // Twice in a quarter of a second, and once with no room at all.
    for (again, reason) in [(DEMO_ROOM, "too_soon"), ("not a room", "bad_room")] {
        let mut desk = Desk::signed_in(&world, &pubkey(&ada));
        desk.ask("roomJoin", json!({ "room": DEMO_ROOM }));
        tokio::time::sleep(Duration::from_millis(100)).await;
        desk.ask("roomState", json!({ "selected": 7 }));
        desk.ask("roomJoin", json!({ "room": again }));
        onlooker.settle().await;
        let refused = json!({ "type": "roomRefused", "data": { "reason": reason } });
        assert!(desk.said().contains(&refused), "{:?}", desk.said());
        assert!(onlooker.others().is_empty(), "{:?}", onlooker.others());
    }
}

/// A graph that stops answering takes back every name it had allowed.
#[actix_web::test]
async fn a_graph_that_stops_answering_names_nothing() {
    let world = World::new().await;
    world.graph.set(NodeVisibility::public(7));
    let (ada, bob) = (world.person().await, world.person().await);
    let mut desk = world.desk(&ada).await;
    let onlooker = world.desk(&bob).await;
    desk.ask("roomState", json!({ "selected": 7, "held": [7] }));
    onlooker.settle().await;
    assert_eq!(onlooker.others()[0]["selected"], 7);

    world.graph.hang();
    // The last answer's age, the wait for the next and a round to tell of it.
    tokio::time::sleep(Duration::from_millis(3600)).await;
    let others = onlooker.others();
    assert_eq!(others[0].get("selected"), None, "{others:?}");
    assert_eq!(others[0].get("held"), None, "{others:?}");
}

/// A node that changes owner while somebody has it selected is taken from the old owner and given
/// to the new, from a headset to a desk as from a desk to a headset.
#[actix_web::test]
async fn a_node_that_changes_owner_follows_its_owner() {
    let world = World::new().await;
    let (ada, bob) = (world.person().await, world.person().await);
    world
        .graph
        .set(NodeVisibility::private_owned_by(5, pubkey(&ada)));
    let desk = world.desk(&ada).await;
    let mut headset = world.headset(&ada).await;
    let onlooker = world.desk(&bob).await;
    headset.hear().await;
    headset
        .say(json!({ "type": "participant_state", "selected": 5, "held": [5] }))
        .await;
    let seen = |desk: &Desk| {
        desk.others()
            .iter()
            .any(|p| p["surface"] == "headset" && p["selected"] == 5 && p["held"] == json!([5]))
    };
    desk.settle().await;
    assert!(seen(&desk), "{:?}", desk.others());
    assert!(!seen(&onlooker), "{:?}", onlooker.others());

    world
        .graph
        .set(NodeVisibility::private_owned_by(5, pubkey(&bob)));
    tokio::time::sleep(Duration::from_millis(1600)).await;
    assert!(!seen(&desk), "no longer hers: {:?}", desk.others());
    // Nor is it his to be told of: she, who points at it, may not see it now.
    assert!(!seen(&onlooker), "{:?}", onlooker.others());
}

/// However fast a desk talks, what it said last is what the others are left with.
#[actix_web::test]
async fn the_last_word_of_a_flood_stands() {
    let world = World::new().await;
    world.graph.set(NodeVisibility::public(7));
    world.graph.set(NodeVisibility::public(8));
    let (ada, bob) = (world.person().await, world.person().await);
    let mut desk = world.desk(&ada).await;
    let onlooker = world.desk(&bob).await;
    for turn in 0..5_000 {
        desk.ask("roomState", json!({ "selected": 7 + turn % 2 }));
    }
    desk.ask("roomState", json!({ "selected": 8, "held": [7] }));
    onlooker.settle().await;
    let others = onlooker.others();
    assert_eq!(others[0]["selected"], 8, "{others:?}");
    assert_eq!(others[0]["held"], json!([7]), "{others:?}");
    assert!(onlooker.said().len() < 8, "{}", onlooker.said().len());
}

/// What a room tells a desk, with when it did.
struct Clock(tokio::time::Instant, Arc<Mutex<Vec<(Duration, String)>>>);

impl Actor for Clock {
    type Context = Context<Self>;
}

impl Handler<RoomView> for Clock {
    type Result = ();

    fn handle(&mut self, view: RoomView, _: &mut Self::Context) {
        let told = (self.0.elapsed(), format!("{view:?}"));
        self.1.lock().unwrap().push(told);
    }
}

/// T29. The frames of somebody who may not see the question also come when they would have come
/// without it, though the answer about it arrives between two rounds while something else has
/// changed. The clock stands still except where everybody waits, so the times are exact.
#[actix_web::test]
async fn an_open_question_does_not_change_when_the_others_hear() {
    tokio::time::pause();
    let did = |key: &Keypair| Did::parse(format!("did:nostr:{}", pubkey(key))).unwrap();
    let (ada, bob, eve) = (key(), key(), key());
    let run = async |shows: bool| {
        let questions = Questions::default();
        questions.allow(&ada, QUESTION);
        questions.allow(&eve, QUESTION);
        let room = PresenceActor::new(RoomId::parse(DEMO_ROOM).unwrap())
            .with_question_sight(Some(Arc::new(questions.clone())))
            .start();
        let start = tokio::time::Instant::now();
        let sit = async |key: &Keypair, name: &str| {
            let told = Arc::new(Mutex::new(Vec::new()));
            let desk = JoinDesk {
                did: did(key),
                name: name.into(),
                receiver: Clock(start, told.clone()).start().recipient(),
            };
            (room.send(desk).await.unwrap().unwrap(), told)
        };
        let (session, _) = sit(&ada, "Ada").await;
        let (_, outsider) = sit(&bob, "Bob").await;
        let (_, editor) = sit(&eve, "Eve").await;
        let state = async || {
            let says = SetParticipantState {
                did: did(&ada),
                surface: Surface::Desk,
                session,
                state: ParticipantState {
                    candidate: shows.then(|| QUESTION.to_owned()),
                    ..Default::default()
                },
            };
            room.send(says).await.unwrap();
        };
        // The room looks every 200 ms and is answered 50 ms later. Somebody comes in between.
        tokio::time::sleep(Duration::from_millis(310)).await;
        state().await;
        tokio::time::sleep(Duration::from_millis(110)).await;
        let _late = sit(&key(), "Cid").await;
        tokio::time::sleep(Duration::from_millis(2000)).await;
        let asked = questions.1.lock().unwrap().len();
        let told = |of: Arc<Mutex<Vec<(Duration, String)>>>| of.lock().unwrap().clone();
        (told(outsider), told(editor), asked)
    };
    let hide_key = |frames: &[(Duration, String)]| -> Vec<(Duration, usize)> {
        frames.iter().map(|(at, text)| (*at, text.len())).collect()
    };
    let (without, _, none) = run(false).await;
    let (with, editor, asked) = run(true).await;
    assert_eq!(
        none, 0,
        "nothing is looked up for a room without a question"
    );
    assert!(asked > 0);
    assert!(editor.iter().any(|(_, text)| text.contains(QUESTION)));
    assert_eq!(with.len(), 2, "who is here, and who came: {with:?}");
    // The one who came late has another key each time, of the same length.
    assert_eq!(hide_key(&with), hide_key(&without));
    assert!(with
        .iter()
        .all(|(_, text)| !text.contains("candidate: Some")));
}

/// An answer that takes longer than the room goes by an old one is waited for all the same, and
/// there is never a second look beside it. Until it comes nobody is told, and the rounds go on.
#[actix_web::test]
async fn an_answer_that_takes_long_counts_when_it_comes() {
    tokio::time::pause();
    let slow = Duration::from_secs(5);
    let (ada, eve) = (key(), key());
    let questions = Questions(Arc::default(), Arc::default(), slow);
    questions.allow(&ada, QUESTION);
    questions.allow(&eve, QUESTION);
    let room = PresenceActor::new(RoomId::parse(DEMO_ROOM).unwrap())
        .with_question_sight(Some(Arc::new(questions.clone())))
        .start();
    let start = tokio::time::Instant::now();
    let sit = async |key: &Keypair| {
        let told = Arc::new(Mutex::new(Vec::new()));
        let desk = JoinDesk {
            did: Did::parse(did(key)).unwrap(),
            name: "Ada".into(),
            receiver: Clock(start, told.clone()).start().recipient(),
        };
        (room.send(desk).await.unwrap().unwrap(), told)
    };
    let (session, _) = sit(&ada).await;
    let (_, editor) = sit(&eve).await;
    let says = SetParticipantState {
        did: Did::parse(did(&ada)).unwrap(),
        surface: Surface::Desk,
        session,
        state: ParticipantState {
            candidate: Some(QUESTION.to_owned()),
            ..Default::default()
        },
    };
    room.send(says).await.unwrap();
    tokio::time::sleep(slow - Duration::from_millis(100)).await;
    let asked = || questions.1.lock().unwrap().len();
    let is_told = || {
        let told = editor.lock().unwrap();
        told.iter()
            .any(|(_, text): &(Duration, String)| text.contains(QUESTION))
    };
    assert_eq!((asked(), is_told()), (1, false));
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(is_told(), "{:?}", editor.lock().unwrap());
}

/// Admits everybody, after as long as the test says.
struct AdmitsAfter(Mutex<Duration>);

impl RoomAdmission for AdmitsAfter {
    fn admit<'a>(&'a self, _: &'a RoomId, _: &'a Did) -> AdmissionFuture<'a> {
        let wait = *self.0.lock().unwrap();
        Box::pin(async move {
            tokio::time::sleep(wait).await;
            Ok(())
        })
    }
}

/// A desk is told that it is in the room before it is told who else is, whenever in the room's round
/// it comes, with a question open or without (ADR-2282). The clock stands still except where
/// everybody waits, so some of these joins reach the room in the very instant of a round.
#[actix_web::test]
async fn a_desk_hears_that_it_is_in_before_it_hears_who_is() {
    const ROUND: u64 = 200;
    tokio::time::pause();
    let (ada, eve) = (key(), key());
    for shows in [false, true] {
        let admission = Arc::new(AdmitsAfter(Mutex::new(Duration::ZERO)));
        let questions = Questions::default();
        questions.allow(&ada, QUESTION);
        questions.allow(&eve, QUESTION);
        let rooms = web::Data::new(PresenceHandlerState {
            registry: new_room_registry(),
            identity_verifier: Arc::new(NostrIdentityVerifier::new()),
            seen_nonces: new_seen_nonce_cache(),
            max_members_per_room: 8,
            admission: admission.clone(),
            node_sight: Arc::new(Graph::default()),
            question_sight: Some(Arc::new(questions)),
        });
        let sit = |who: &Keypair| {
            let said = Arc::new(Mutex::new(Vec::new()));
            let mut desk = Desk {
                link: DeskLink::new(Some(rooms.clone())),
                browser: Browser(said.clone()).start(),
                said,
            };
            desk.link.signed_in_as(Some(&pubkey(who)));
            desk.ask("roomJoin", json!({ "room": DEMO_ROOM, "name": "Ada" }));
            desk
        };
        // The room begins with her, so its rounds are whole multiples of ROUND from here.
        let start = tokio::time::Instant::now();
        let mut holder = sit(&ada);
        tokio::time::sleep(Duration::from_millis(10)).await;
        holder.ask(
            "roomState",
            json!({ "candidate": shows.then_some(QUESTION) }),
        );
        let mut wrong = Vec::new();
        for after in 0..=2 * ROUND {
            tokio::time::sleep_until(start + Duration::from_millis((after + 1) * 5 * ROUND)).await;
            *admission.0.lock().unwrap() = Duration::from_millis(after);
            let mut desk = sit(&eve);
            tokio::time::sleep(Duration::from_millis(3 * ROUND)).await;
            let kinds = desk.kinds();
            if kinds != ["roomJoined", "roomParticipants"] {
                wrong.push((after, kinds));
            }
            let others = desk.others();
            assert_eq!(others[0]["did"], did(&ada));
            assert_eq!(others[0].get("candidate").is_some(), shows, "{others:?}");
            desk.ask("roomLeave", json!({}));
        }
        assert!(wrong.is_empty(), "question open: {shows}: {wrong:?}");
    }
}
