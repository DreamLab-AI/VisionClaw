//! The candidate routes as the server mounts them (ADR-2281): who may use them, what they say
//! before and after the caller's own verdict, and that whatever is left out leaves no sign.
//!
//! The corpus, the graph and the people are made up. A test has its own stores; the role store is
//! one for the process, so every test makes new keys.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use actix::{Actor, ActorContext};
use actix_web::body::MessageBody;
use actix_web::dev::ServiceResponse;
use actix_web::http::{Method, StatusCode};
use actix_web::{test, web, App};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use nostr_sdk::prelude::{EventBuilder, JsonUtil, Keys, Kind, Tag, TagKind};
use serde_json::{json, Value};
use tokio::sync::OnceCell;

use visionclaw_candidate::*;
use visionclaw_domain::models::{graph::GraphData, node::Node};
use visionclaw_server::actors::graph_service_supervisor::GraphServiceSupervisor;
use visionclaw_server::actors::messages::ReloadGraphFromDatabase;
use visionclaw_server::actors::presence_actor::{
    JoinDesk, LeaveDesk, PresenceActor, RoomView, SessionId, SetParticipantState,
};
use visionclaw_server::adapters::sqlite_candidate_repository::CANDIDATES_DB;
use visionclaw_server::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use visionclaw_server::adapters::whelk_inference_engine::WhelkInferenceEngine;
use visionclaw_server::adapters::{
    OxigraphGraphRepository, OxigraphOntologyRepository, SqliteCandidateRepository,
    SqliteShareRepository,
};
use visionclaw_server::handlers::candidate_handler::{CoAnalysis, CoAnalysisParts};
use visionclaw_server::handlers::graph_export_handler::GraphExportHandler;
use visionclaw_server::handlers::presence_handler::{new_room_registry, PresenceRoomRegistry};
use visionclaw_server::middleware::SignedBody;
use visionclaw_server::models::rbac::UserRole;
use visionclaw_server::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use visionclaw_server::services::corpus_source::{
    CorpusPage, CorpusSource, GitHubSource, LocalDirectorySource, SourceDescriptor,
};
use visionclaw_server::services::github::content_enhanced::EnhancedContentAPI;
use visionclaw_server::services::github::{GitHubClient, GitHubConfig};
use visionclaw_server::services::github_sync_service::GitHubSyncService;
use visionclaw_server::services::headset_signer::HeadsetSigner;
use visionclaw_server::services::nostr_service::NostrService;
use visionclaw_server::services::question_sight::{QuestionLook, QuestionSight};
use visionclaw_server::services::role_store::{set_global_role_store, CallerAuthority, RoleStore};
use visionclaw_server::services::room_admission::{ConfiguredRoomAdmission, PresenceRoomSettings};
use visionclaw_server::utils::auth::nip98_request_url;
use visionclaw_server::utils::nip98::{build_auth_header, generate_nip98_token, Nip98Config};
use visionclaw_server::{api_routes, handlers};
use visionclaw_xr_presence::{Did, ParticipantState, RoomId, Surface};

mod presence_client;

/// In every field of a finding that can hold a text, and nowhere else.
const CANARY: &str = "planted-canary";
/// The score, as it is written in JSON.
const SCORE: f64 = 0.8125;
const PRIVATE_ROOM: &str = "urn:visionclaw:room:sha256-12-0123456789ab";
const OPEN_ROOM: &str = "urn:visionclaw:room:sha256-12-ba9876543210";

static NONCE: AtomicUsize = AtomicUsize::new(0);
static ROLES: OnceCell<Arc<RoleStore>> = OnceCell::const_new();

async fn roles() -> Arc<RoleStore> {
    let made = ROLES.get_or_init(|| async {
        for unset in [
            "RBAC_GATE_MODE",
            "VISIONCLAW_DEV_MODE",
            "POWER_USER_PUBKEYS",
            "RBAC_DEFAULT_ROLE",
            "PUBLIC_DEMO",
        ] {
            std::env::remove_var(unset);
        }
        // Unsigned reads get past the gate, so the routes' own check is what refuses them.
        std::env::set_var("RBAC_PUBLIC_READS", "1");
        let conn = tokio_rusqlite::Connection::open_in_memory().await.unwrap();
        let store = Arc::new(RoleStore::new(Arc::new(conn)).await.unwrap());
        assert!(set_global_role_store(store.clone()).is_ok());
        store
    });
    made.await.clone()
}

async fn someone(role: UserRole) -> Keys {
    let keys = Keys::generate();
    let store = roles().await;
    store.set(&hex(&keys), role, None).await.unwrap();
    keys
}

fn hex(keys: &Keys) -> String {
    keys.public_key().to_hex()
}

fn page(name: &str) -> PageName {
    PageName::new(name).unwrap()
}

fn token(text: &str) -> Token {
    Token::new(text).unwrap()
}

fn link(a: &str, b: &str) -> Question {
    Question::missing_link(page(a), page(b), Relation::Unstated).unwrap()
}

fn id_of(question: &Question) -> String {
    visionclaw_domain::uri::candidate(question.canonical_bytes())
}

/// The file of a public page.
fn public(name: &str, body: &str) -> String {
    format!("---\npublic: true\ntitle: The {name}\n---\n{body}\n")
}

/// `words` in `file`, which is the page `name`.
fn passage(name: &str, file: &str, words: &str) -> PassageRef {
    let start = u32::try_from(file.find(words).unwrap()).unwrap();
    let end = start + u32::try_from(words.len()).unwrap();
    let place = ByteRange::new(start, end).unwrap();
    PassageRef::Page {
        page: page(name),
        excerpt: Excerpt::of(file.as_bytes(), place).unwrap(),
    }
}

/// A candidate with the canary in its finding.
fn found(question: Question, evidence: Evidence) -> BundleCandidate {
    let method = MethodRef {
        name: token(CANARY),
        version: token(CANARY),
    };
    BundleCandidate {
        question,
        evidence,
        finding: Finding {
            score: SCORE,
            simplest: SimplestMethod::Found {
                method: method.clone(),
            },
            comparison: Some(Comparison {
                against: method,
                reviewed: 90_917,
                gain: 0.25,
                low: 0.125,
                high: 0.375,
            }),
            novelty: Some(Novelty::D4),
        },
    }
}

/// A hand-written bundle. Its method and its generation have the canary in their names.
fn bundle(generation: &str, synthetic: bool, candidates: Vec<BundleCandidate>) -> Bundle {
    let run = RunHeader {
        generation: token(&format!("{CANARY}-{generation}")),
        synthetic,
        method: MethodRef {
            name: token(CANARY),
            version: token(CANARY),
        },
        seed: 1,
        source_digest: Sha256Digest::of(b"code"),
    };
    let named = |c: &BundleCandidate| c.evidence.named_pages(&c.question);
    let pages: BTreeSet<PageName> = candidates.iter().flat_map(named).collect();
    let digests = pages.into_iter().map(|page| PageDigest {
        digest: Sha256Digest::of(page.as_str().as_bytes()),
        page,
    });
    let digests: BTreeMap<PageName, Sha256Digest> = digests.map(|d| (d.page, d.digest)).collect();
    Bundle::new(run, candidates, &digests).unwrap()
}

struct Reply {
    status: StatusCode,
    headers: BTreeMap<String, String>,
    text: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or_else(|_| panic!("{}", self.text))
    }

    /// Status, body and headers, for comparing two replies. The rate limiter counts on.
    fn face(&self) -> (StatusCode, &str, Vec<(&String, &String)>) {
        let same = self.headers.iter();
        let same = same.filter(|(name, _)| !name.starts_with("x-ratelimit"));
        (self.status, &self.text, same.collect())
    }

    fn is(&self, status: u16, error: &str) {
        assert_eq!(self.status, status, "{}", self.text);
        assert_eq!(self.json(), json!({ "error": error }));
    }
}

/// How a request is signed.
#[derive(Clone, Copy)]
enum Sign<'a> {
    Nobody,
    /// With the hash of the body, if there is one.
    By(&'a Keys),
    /// Without the hash.
    WithoutBody(&'a Keys),
    /// With a session key bound to the person of the second one.
    Session(&'a Keys, &'a Keys),
}

/// What a browser sends that signs with a session key: as any other, and it names the person.
fn session_header(session: &Keys, of: &Keys, url: String, method: &str, body: &str) -> String {
    let tag = |name: &str, value: String| Tag::custom(TagKind::Custom(name.into()), [value]);
    let mut tags = vec![
        tag("u", url),
        tag("method", method.into()),
        tag("session", hex(of)),
    ];
    if !body.is_empty() {
        let digest = Sha256Digest::of(body.as_bytes()).to_string();
        tags.push(tag("payload", digest));
    }
    let event = EventBuilder::new(Kind::HttpAuth, "").tags(tags);
    let event = event.sign_with_keys(session).unwrap().as_json();
    build_auth_header(&BASE64.encode(event))
}

/// The server of a [`World`] with everything mounted, with the experiment on or off. A macro,
/// because the type of what it makes has no name here.
macro_rules! server {
    ($world:expr, $on:expr) => {{
        let world: &World = $world;
        let limit = handlers::memory_cloud_query_rate_limit(60);
        let state = $on.then(|| world.state.clone());
        let app = App::new()
            .app_data(world.nostr.clone())
            .wrap(SignedBody)
            .configure(|cfg| api_routes::mount(cfg, world.export.clone(), limit, state));
        test::init_service(app).await
    }};
}

/// A request with a signature over its address and, if asked for, its body.
fn signed(how: (&str, &str), sign: Sign<'_>, body: &str) -> test::TestRequest {
    let (method, path) = how;
    // A signature is single-use, and two for one address in one second are the same event.
    let sep = if path.contains('?') { '&' } else { '?' };
    let uri = format!("{path}{sep}n={}", NONCE.fetch_add(1, Ordering::SeqCst));
    let method = Method::from_bytes(method.as_bytes()).unwrap();
    let mut request = test::TestRequest::with_uri(&uri).method(method.clone());
    let signed = match sign {
        Sign::Nobody | Sign::Session(..) => None,
        Sign::By(keys) => Some((keys, Some(body.to_string()).filter(|b| !b.is_empty()))),
        Sign::WithoutBody(keys) => Some((keys, None)),
    };
    if let Some((keys, body)) = signed {
        let probe = test::TestRequest::with_uri(&uri).to_http_request();
        let config = Nip98Config {
            url: nip98_request_url(&probe),
            method: method.to_string(),
            body,
        };
        let token = generate_nip98_token(keys, &config).unwrap();
        request = request.insert_header(("Authorization", build_auth_header(&token)));
    }
    if let Sign::Session(keys, of) = sign {
        let probe = test::TestRequest::with_uri(&uri).to_http_request();
        let url = nip98_request_url(&probe);
        let header = session_header(keys, of, url, method.as_str(), body);
        request = request.insert_header(("Authorization", header));
    }
    request.set_payload(body.to_string())
}

async fn read_reply<B: MessageBody>(reply: Result<ServiceResponse<B>, actix_web::Error>) -> Reply {
    match reply {
        Ok(reply) => {
            let status = reply.status();
            let headers = reply
                .headers()
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_str().unwrap_or("?").to_string()));
            let headers = headers.collect();
            let text = test::read_body(reply).await;
            Reply {
                status,
                headers,
                text: String::from_utf8(text.to_vec()).unwrap(),
            }
        }
        Err(e) => {
            let reply = e.error_response();
            Reply {
                status: reply.status(),
                headers: BTreeMap::new(),
                text: String::new(),
            }
        }
    }
}

/// Something that a test can hold up, and wait for somebody to come to.
#[derive(Default)]
struct Gate {
    shut: tokio::sync::Mutex<()>,
    came: AtomicUsize,
}

impl Gate {
    async fn pass(&self) {
        self.came.fetch_add(1, Ordering::SeqCst);
        drop(self.shut.lock().await);
    }

    async fn somebody_comes(&self) {
        while self.came.load(Ordering::SeqCst) == 0 {
            actix_web::rt::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }
}

/// The corpus of a [`World`]: files, which a test can hold up or put out of reach.
struct Vault {
    files: LocalDirectorySource,
    listing: Gate,
    fetching: Gate,
    /// The corpus cannot be listed.
    away: AtomicBool,
    /// With it every file is asked of GitHub too, before it is read here.
    github: std::sync::OnceLock<GitHubSource>,
}

impl Vault {
    fn new(dir: &std::path::Path) -> Arc<Self> {
        let bases = vec!["knowledge".into(), "working".into()];
        Arc::new(Self {
            files: LocalDirectorySource::new(dir, bases),
            listing: Gate::default(),
            fetching: Gate::default(),
            away: AtomicBool::new(false),
            github: Default::default(),
        })
    }
}

#[async_trait::async_trait]
impl CorpusSource for Vault {
    fn describe(&self) -> SourceDescriptor {
        self.files.describe()
    }
    fn base_paths(&self) -> &[String] {
        self.files.base_paths()
    }
    async fn list_pages(&self) -> Result<Vec<CorpusPage>, String> {
        self.listing.pass().await;
        if self.away.load(Ordering::SeqCst) {
            return Err("out of reach".into());
        }
        self.files.list_pages().await
    }
    fn incomplete_listings(&self) -> u64 {
        self.files.incomplete_listings()
    }
    async fn list_pages_under(&self, prefix: &str) -> Result<Vec<CorpusPage>, String> {
        self.files.list_pages_under(prefix).await
    }
    async fn fetch_page(&self, page: &CorpusPage) -> Result<String, String> {
        self.fetching.pass().await;
        if let Some(github) = self.github.get() {
            let there = github.page_at(&page.path).unwrap();
            assert!(github.fetch_page(&there).await.is_err(), "a stand-in");
        }
        self.files.fetch_page(page).await
    }
    async fn vocabulary(&self) -> Result<Option<vault_core::vocabulary::Vocabulary>, String> {
        self.files.vocabulary().await
    }
    async fn roster(&self) -> Result<Option<vault_core::roster::Roster>, String> {
        self.files.roster().await
    }
}

struct World {
    dir: tempfile::TempDir,
    vault: Arc<Vault>,
    graph: actix::Addr<GraphServiceSupervisor>,
    pages: Arc<OxigraphGraphRepository>,
    export: web::Data<GraphExportHandler>,
    state: web::Data<CoAnalysis>,
    present: PresenceRoomRegistry,
    store: Arc<SqliteCandidateRepository>,
    record: Arc<SqliteSettingsRepository>,
    nostr: web::Data<NostrService>,
    server: Keys,
    editor: Keys,
    admin: Keys,
}

impl World {
    /// These pages, all public, are in the corpus and in the graph.
    async fn new(files: &[(&str, &str)]) -> Self {
        Self::with_trial(files, false).await
    }

    /// The same. Bundles of the real corpus are taken if the owner's trial is on.
    async fn with_trial(files: &[(&str, &str)], trial: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            write(dir.path(), name, text);
        }
        let store = oxigraph::store::Store::new().unwrap();
        let pages = Arc::new(OxigraphGraphRepository::from_store(Arc::new(store)));
        let client = visionclaw_server::actors::ClientCoordinatorActor::new().start();
        let graph = GraphServiceSupervisor::new(pages.clone(), client).start();
        let shares = SqliteShareRepository::open(&dir.path().join("shares.sqlite3")).await;
        let export = GraphExportHandler::new(dir.path().into(), Arc::new(shares.unwrap()));
        let server = someone(UserRole::Editor).await;
        let present = new_room_registry();
        let vault = Vault::new(dir.path());
        let (state, store, record) = state(&vault, &dir, &graph, &server, &present, trial).await;
        // As after the first sync.
        store.mark_checked();
        let world = Self {
            state: web::Data::new(state),
            present,
            store,
            record,
            graph,
            pages,
            export: web::Data::new(export),
            nostr: web::Data::new(NostrService::new()),
            server,
            editor: someone(UserRole::Editor).await,
            admin: someone(UserRole::Admin).await,
            dir,
            vault,
        };
        let names: Vec<&str> = files.iter().map(|(name, _)| *name).collect();
        world.show_in_graph(&names).await;
        world
    }

    /// The graph holds these pages from now on, all public.
    async fn show_in_graph(&self, names: &[&str]) {
        let nodes = names.iter().zip(1..).map(|(name, id)| {
            let mut node = Node::new_with_id(name.to_string(), Some(id));
            let marks = [("public", "true"), ("file_token", "t")];
            node.metadata = marks.map(|(k, v)| (k.to_string(), v.to_string())).into();
            node
        });
        let graph = GraphData {
            nodes: nodes.collect(),
            ..Default::default()
        };
        self.pages.save_graph(&graph).await.unwrap();
        let loaded = self.graph.send(ReloadGraphFromDatabase).await;
        loaded.unwrap().unwrap();
    }

    fn write(&self, name: &str, text: &str) {
        write(self.dir.path(), name, text);
    }

    /// The sync over the same corpus, graph, record and store.
    fn sync_service(&self) -> GitHubSyncService {
        let onto = OxigraphOntologyRepository::from_store(self.pages.store().clone());
        GitHubSyncService::new(
            self.vault.clone(),
            self.pages.clone() as Arc<dyn KnowledgeGraphRepository>,
            Arc::new(onto),
            self.record.clone(),
            Arc::new(tokio::sync::RwLock::new(WhelkInferenceEngine::new())),
        )
        .with_candidates(Some(self.store.clone()))
    }

    /// One sync, after which the server holds the new graph.
    async fn sync(&self, service: &GitHubSyncService) {
        service.sync_graphs().await.unwrap();
        let loaded = self.graph.send(ReloadGraphFromDatabase).await;
        loaded.unwrap().unwrap();
    }

    fn sql(&self, file: &str, sql: &str) {
        let db = rusqlite::Connection::open(self.dir.path().join(file)).unwrap();
        db.execute_batch(sql).unwrap();
    }

    /// One request to a server that mounts everything, with the experiment on or off.
    async fn ask(&self, on: bool, how: (&str, &str), sign: Sign<'_>, body: &str) -> Reply {
        self.send(on, signed(how, sign, body)).await
    }

    async fn send(&self, on: bool, request: test::TestRequest) -> Reply {
        let app = server!(self, on);
        read_reply(test::try_call_service(&app, request.to_request()).await).await
    }

    async fn get(&self, path: &str, who: &Keys) -> Reply {
        self.ask(true, ("GET", path), Sign::By(who), "").await
    }

    /// A new session key, bound as a browser does it.
    async fn session_key_of(&self, keys: &Keys) -> Keys {
        let session = Keys::generate();
        let url = "http://localhost/api/auth/nostr/session-key";
        let tag = |name: &str, value: &str| Tag::custom(TagKind::Custom(name.into()), [value]);
        let proof = EventBuilder::new(Kind::Custom(27236), "")
            .tags([
                tag("principal", &hex(keys)),
                tag("u", url),
                tag("expires", "600"),
                tag("nonce", "1"),
            ])
            .sign_with_keys(&session)
            .unwrap()
            .as_json();
        let body = json!({ "sessionPubkey": hex(&session), "expiresIn": 600, "proof": proof });
        let body = body.to_string();
        let config = Nip98Config {
            url: url.into(),
            method: "POST".into(),
            body: Some(body.clone()),
        };
        let header = build_auth_header(&generate_nip98_token(keys, &config).unwrap());
        let bound = self.nostr.bind_session_key(&header, url, &body).await;
        assert!(bound.is_ok(), "{:?}", bound.err());
        session
    }

    /// Every method on every one of `paths` gives this caller what a path without a route gives.
    /// Returns the statuses of reads and of writes.
    async fn finds_nothing(
        &self,
        on: bool,
        paths: &BTreeSet<String>,
        who: &str,
        sign: Sign<'_>,
    ) -> [BTreeSet<u16>; 2] {
        let app = server!(self, on);
        let ask = |how: (&str, &str)| {
            let sent = test::try_call_service(&app, signed(how, sign, "{}").to_request());
            async move { read_reply(sent.await).await }
        };
        let mut statuses = [BTreeSet::new(), BTreeSet::new()];
        for path in paths {
            let other = path.replacen("candidates", "candidatez", 1);
            for method in METHODS {
                let here = ask((method, path)).await;
                let there = ask((method, &other)).await;
                assert_eq!(here.face(), there.face(), "{method} {path} as {who}");
                let is_write = !["GET", "HEAD"].contains(&method);
                statuses[usize::from(is_write)].insert(here.status.as_u16());
            }
        }
        statuses
    }

    /// A new headset, paired with the person of `keys`.
    async fn headset_of(&self, keys: &Keys) -> Keys {
        let device = Keys::generate();
        self.pair(&device, &hex(keys));
        device
    }

    fn pair(&self, device: &Keys, human: &str) {
        let row = format!(
            "INSERT INTO headset_signer_pairings
               (device_pubkey, human_pubkey, signer_pubkey, relays_json, client_secret_hex)
             VALUES ('{}', '{human}', '{human}', '[]', '');",
            hex(device)
        );
        self.sql("headset-signer.sqlite3", &row);
    }

    /// The room `id`, with the server's own rule for who is told of a question.
    fn room(&self, id: &str) -> actix::Addr<PresenceActor> {
        let start = || {
            PresenceActor::new(RoomId::parse(id).unwrap())
                .with_question_sight(Some(self.state.clone().into_inner()))
                .start()
        };
        self.present.entry(id.into()).or_insert_with(start).clone()
    }

    /// Whoever holds `keys` sits down in the room `id`.
    async fn enter(&self, id: &str, keys: &Keys) -> Seat {
        let told = Told::default();
        let desk = JoinDesk {
            did: did(keys),
            name: "Ada".into(),
            receiver: Listener(told.clone()).start().recipient(),
        };
        let room = self.room(id);
        let session = room.send(desk).await.unwrap().unwrap();
        Seat {
            did: did(keys),
            room,
            session,
            told,
        }
    }

    /// Which of `who` the room may tell of the question `id`.
    async fn told_of(&self, id: &str, who: &[&Keys]) -> Vec<bool> {
        let asked = QuestionLook {
            shown: who.iter().map(|keys| (hex(keys), id.to_string())).collect(),
            keys: who.iter().map(|keys| hex(keys)).collect(),
        };
        let access = self.state.clone().into_inner().look(asked).await;
        who.iter()
            .map(|keys| access.may_see(&hex(keys), id))
            .collect()
    }

    async fn load(&self, bundle: &Bundle) {
        let text = bundle.to_json().unwrap();
        let how = ("POST", "/api/candidates/runs");
        let reply = self.ask(true, how, Sign::By(&self.admin), &text).await;
        assert_eq!(reply.status, 204, "{}", reply.text);
        assert!(reply.text.is_empty());
    }

    async fn judge(&self, id: &str, who: &Keys, body: Value) -> Reply {
        let path = format!("/api/candidates/{id}/verdicts");
        let how = ("POST", path.as_str());
        self.ask(true, how, Sign::By(who), &body.to_string()).await
    }

    /// Read the candidate and give a verdict on what was read.
    async fn read_and_judge(&self, id: &str, who: &Keys, verdict: &str, revision: bool) -> Reply {
        let seen = self.get(&format!("/api/candidates/{id}"), who).await;
        let basis = seen.json()["basis"].clone();
        let body = json!({ "verdict": verdict, "basis": basis, "revision": revision });
        self.judge(id, who, body).await
    }

    async fn ids(&self, query: &str, who: &Keys) -> (Vec<String>, bool) {
        let reply = self.get(&format!("/api/candidates{query}"), who).await;
        assert_eq!(reply.status, 200, "{}", reply.text);
        let list: CandidateList = serde_json::from_str(&reply.text).unwrap();
        let ids = list.items.iter().map(|item| item.id.to_string());
        (ids.collect(), list.more)
    }
}

fn did(keys: &Keys) -> Did {
    Did::parse(format!("did:nostr:{}", hex(keys))).unwrap()
}

/// The lists that a room has sent somebody.
type Told = Arc<std::sync::Mutex<Vec<String>>>;

struct Listener(Told);

impl Actor for Listener {
    type Context = actix::Context<Self>;
}

impl actix::Handler<RoomView> for Listener {
    type Result = ();

    fn handle(&mut self, view: RoomView, _: &mut Self::Context) {
        if let RoomView::Participants(people) = view {
            let text = serde_json::to_string(&people).unwrap();
            self.0.lock().unwrap().push(text);
        }
    }
}

/// Somebody in a room.
struct Seat {
    did: Did,
    room: actix::Addr<PresenceActor>,
    session: SessionId,
    told: Told,
}

/// Longer than a room takes to look and to tell.
const ROUND: std::time::Duration = std::time::Duration::from_millis(900);

impl Seat {
    async fn shows(&self, question: Option<&str>) {
        let says = SetParticipantState {
            did: self.did.clone(),
            surface: Surface::Desk,
            session: self.session,
            state: ParticipantState {
                candidate: question.map(Into::into),
                ..Default::default()
            },
        };
        self.room.send(says).await.unwrap();
        actix_web::rt::time::sleep(ROUND).await;
    }

    async fn leaves(self) {
        let leave = LeaveDesk {
            did: self.did,
            session: self.session,
        };
        self.room.send(leave).await.unwrap();
    }

    fn told(&self) -> Vec<String> {
        self.told.lock().unwrap().clone()
    }
}

/// The state of the routes over the files in `dir`.
async fn state(
    vault: &Arc<Vault>,
    dir: &tempfile::TempDir,
    graph: &actix::Addr<GraphServiceSupervisor>,
    server: &Keys,
    present: &PresenceRoomRegistry,
    takes_real_bundles: bool,
) -> (
    CoAnalysis,
    Arc<SqliteCandidateRepository>,
    Arc<SqliteSettingsRepository>,
) {
    let dir = dir.path();
    let record = SqliteSettingsRepository::open(&dir.join("settings.sqlite3")).await;
    let store = SqliteCandidateRepository::open(&dir.join(CANDIDATES_DB)).await;
    let members = dir.join("members.json");
    std::fs::write(&members, json!({ PRIVATE_ROOM: [] }).to_string()).unwrap();
    let rooms = PresenceRoomSettings::from_values(None, Some(PRIVATE_ROOM), members.to_str());
    let (store, record) = (Arc::new(store.unwrap()), Arc::new(record.unwrap()));
    let state = CoAnalysis::new(CoAnalysisParts {
        store: store.clone(),
        graph: graph.clone(),
        record: record.clone(),
        corpus: vault.clone(),
        roles: Some(roles().await),
        headsets: Some(Arc::new(HeadsetSigner::open(dir).await.unwrap())),
        rooms: ConfiguredRoomAdmission::new(rooms, Some(roles().await)),
        present: present.clone(),
        server_key: Some(hex(server)),
        takes_real_bundles,
    });
    (state, store, record)
}

fn write(root: &std::path::Path, name: &str, text: &str) {
    let dir = root.join("knowledge");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{name}.md")), text).unwrap();
}

/// Four public pages.
async fn world() -> World {
    world_with_trial(false).await
}

async fn world_with_trial(trial: bool) -> World {
    let names = ["Kettle", "Teapot", "Tray", "Spoon"];
    let files = names.map(|name| (name, public(name, &format!("{name} is old."))));
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
    World::with_trial(&files, trial).await
}

/// Kettle and Teapot, with a passage of the Kettle.
fn kettle() -> (String, BundleCandidate) {
    let question = link("Kettle", "Teapot");
    let file = public("Kettle", "Kettle is old.");
    let evidence = Evidence {
        passages_for: vec![passage("Kettle", &file, "Kettle is old.")],
        ..Default::default()
    };
    (id_of(&question), found(question, evidence))
}

/// Every route, with an identifier that could be one.
fn routes(id: &str) -> Vec<(&'static str, String)> {
    vec![
        ("GET", "/api/candidates".into()),
        ("GET", format!("/api/candidates/{id}")),
        ("POST", format!("/api/candidates/{id}/verdicts")),
        ("GET", format!("/api/candidates/{id}/proposal")),
        ("DELETE", "/api/candidates/verdicts/mine".into()),
        ("POST", "/api/candidates/verdicts/erase".into()),
        ("POST", "/api/candidates/runs".into()),
    ]
}

const ERASE: (&str, &str) = ("POST", "/api/candidates/verdicts/erase");

const METHODS: [&str; 6] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"];

#[actix_web::test]
async fn with_the_experiment_off_every_path_is_an_unknown_route() {
    let w = world().await;
    let (id, candidate) = kettle();
    w.load(&bundle("g1", true, vec![candidate])).await;
    let nobody = Keys::generate();
    let viewer = someone(UserRole::Viewer).await;
    let callers = [
        Sign::Nobody,
        Sign::By(&nobody),
        Sign::By(&viewer),
        Sign::By(&w.editor),
        Sign::By(&w.admin),
    ];
    for (who, sign) in callers.into_iter().enumerate() {
        w.finds_nothing(false, &paths(&id), &format!("caller {who}"), sign)
            .await;
    }
}

/// The paths of [`routes`], and some beside them.
fn paths(id: &str) -> BTreeSet<String> {
    let beside = [
        "/api/candidates/x/y/z",
        "/api/candidates/runs/1",
        "/api/candidates/verdicts/y",
    ];
    let known = routes(id).into_iter().map(|(_, path)| path);
    known.chain(beside.map(String::from)).collect()
}

#[actix_web::test]
async fn with_it_on_another_method_or_path_is_still_an_unknown_route() {
    let w = world().await;
    let unknown = w.get("/api/no-such-route", &w.admin).await;
    assert_eq!(unknown.status, 404);
    assert!(unknown.text.is_empty());
    let known = routes("x");
    let headset = w.headset_of(&w.admin).await;
    for path in paths("x") {
        for method in METHODS {
            // `runs` and `verdicts` are also what an identifier could look like.
            if known.contains(&(method, path.clone())) {
                continue;
            }
            let reply = w.ask(true, (method, &path), Sign::By(&w.admin), "{}").await;
            assert_eq!(reply.face(), unknown.face(), "{method} {path}");
            // The headset's own key has no role: the same as on any path for a key like it.
            let other = path.replacen("candidates", "candidatez", 1);
            let reply = w.ask(true, (method, &path), Sign::By(&headset), "{}").await;
            let other = w
                .ask(true, (method, &other), Sign::By(&headset), "{}")
                .await;
            assert_eq!(reply.face(), other.face(), "{method} {path} from a headset");
        }
    }
}

#[actix_web::test]
async fn only_a_person_who_is_an_editor_gets_in() {
    let w = world().await;
    let (id, candidate) = kettle();
    w.load(&bundle("g1", true, vec![candidate])).await;
    let unknown = w.get("/api/no-such-route", &w.editor).await;

    // Headsets: the person counts, whatever role the device's key has.
    let viewer = someone(UserRole::Viewer).await;
    let (of_editor, of_viewer) = (Keys::generate(), someone(UserRole::Editor).await);
    let (of_nobody, unpaired) = (someone(UserRole::Editor).await, Keys::generate());
    w.pair(&of_editor, &hex(&w.editor));
    w.pair(&of_viewer, &hex(&viewer));
    w.pair(&of_nobody, &hex(&Keys::generate()));
    // Keys that the roster has as something else than a person, though they have the role.
    let (agent, firm) = (
        someone(UserRole::Admin).await,
        someone(UserRole::Editor).await,
    );
    let roster = format!(
        "principals:\n  - did: did:nostr:{}\n    label: firm\n    kind: organisation\n\
         generators:\n  - did: did:nostr:{}\n    label: agent\n    kind: agent\n    principal: did:nostr:{}\n",
        hex(&firm),
        hex(&agent),
        hex(&w.editor),
    );
    std::fs::create_dir_all(w.dir.path().join("ontology")).unwrap();
    std::fs::write(w.dir.path().join("ontology/attribution.yaml"), roster).unwrap();

    let nobody = Keys::generate();
    let outside = [
        ("nobody known", &nobody),
        ("a viewer", &viewer),
        ("a viewer's headset", &of_viewer),
        ("a stranger's headset", &of_nobody),
        ("a headset that is not paired", &unpaired),
        ("an agent", &agent),
        ("an organisation", &firm),
        ("the server itself", &w.server),
    ];
    // Final review, m1. Reads are 404 to them all. A write is 404 to a key that has the level of a
    // write, and 403 to one below it, as an unknown key is by default: on any path.
    let paths = paths(&id);
    for (who, keys) in outside {
        let low = ["nobody known", "a viewer", "a headset that is not paired"].contains(&who);
        for sign in [Sign::By(keys), Sign::WithoutBody(keys)] {
            let [reads, writes] = w.finds_nothing(true, &paths, who, sign).await;
            assert_eq!(reads, BTreeSet::from([404]), "{who}");
            assert_eq!(
                writes,
                BTreeSet::from([if low { 403 } else { 404 }]),
                "{who}"
            );
        }
    }
    // The gate refuses unsigned writes on every path, known or not.
    let [reads, writes] = w.finds_nothing(true, &paths, "nobody", Sign::Nobody).await;
    assert_eq!([reads, writes], [[404].into(), [401].into()]);
    // What names somebody without a signature.
    for (name, value) in [
        ("Authorization", "Bearer dev-session-token".to_string()),
        ("X-Nostr-Pubkey", hex(&w.editor)),
        ("X-Agent-Key", "secret".to_string()),
    ] {
        let request = test::TestRequest::get().uri("/api/candidates");
        let reply = w.send(true, request.insert_header((name, value))).await;
        assert_eq!(reply.face(), unknown.face(), "{name}");
    }

    let owner = someone(UserRole::Owner).await;
    for (who, keys) in [
        ("an editor", &w.editor),
        ("an editor's headset", &of_editor),
        ("an administrator", &w.admin),
        ("the owner", &owner),
    ] {
        assert_eq!(w.ids("", keys).await, (vec![id.clone()], false), "{who}");
    }
    // A verdict from the headset is the person's own.
    let given = w.read_and_judge(&id, &of_editor, "wrong", false).await;
    assert_eq!(given.json()["verdicts"][0]["author"], hex(&w.editor));
    assert_eq!(given.json()["verdicts"][0]["own"], true);
    let own = w.get(&format!("/api/candidates/{id}"), &w.editor).await;
    assert_eq!(own.json()["view"], "revealed");
}

#[actix_web::test]
async fn an_editor_does_not_load_runs_or_erase_others() {
    let w = world().await;
    let run = bundle("g1", true, vec![kettle().1]).to_json().unwrap();
    let load = ("POST", "/api/candidates/runs");
    let refused = w.ask(true, load, Sign::By(&w.editor), &run).await;
    refused.is(403, "admin-only");
    let body = json!({ "person": hex(&w.admin) }).to_string();
    let refused = w.ask(true, ERASE, Sign::By(&w.editor), &body).await;
    refused.is(403, "admin-only");
    assert_eq!(w.ids("", &w.editor).await, (vec![], false));
}

#[actix_web::test]
async fn a_blind_reply_has_nothing_of_findings_or_verdicts() {
    let w = world().await;
    let (id, candidate) = kettle();
    w.load(&bundle("g1", true, vec![candidate])).await;
    let path = format!("/api/candidates/{id}");
    let (a, b) = (&w.editor, &someone(UserRole::Editor).await);

    let before = w.get(&path, b).await;
    let list_before = w.get("/api/candidates", b).await;
    // A judges, revises and has a proposal drafted.
    let given = w.read_and_judge(&id, a, "worth-pursuing", false).await;
    assert_eq!(given.status, 200, "{}", given.text);
    let revised = w.read_and_judge(&id, a, "worth-pursuing", true).await;
    assert_eq!(revised.status, 200, "{}", revised.text);
    let drafted = w.get(&format!("{path}/proposal"), a).await;
    assert_eq!(drafted.status, 200, "{}", drafted.text);

    let after = w.get(&path, b).await;
    assert_eq!(after.face(), before.face(), "B cannot tell that A was here");
    let list_after = w.get("/api/candidates", b).await;
    assert_eq!(list_after.face(), list_before.face());
    let no_verdict = w.get(&format!("{path}/proposal"), b).await;
    no_verdict.is(409, "not-worth-pursuing");

    for reply in [&after, &list_after, &no_verdict] {
        assert_eq!(reply.headers["cache-control"], "no-store");
        for hint in [CANARY, "0.8125", "0.375", ":90917", "\"D4\"", &hex(a)] {
            assert!(!reply.text.contains(hint), "{hint} in {}", reply.text);
        }
    }
    let blind = after.json();
    assert_eq!(blind["view"], "blind");
    let allowed: BTreeSet<String> = BLIND_REPLY_KEY_PATHS
        .iter()
        .map(|k| k.to_string())
        .collect();
    let sent = key_paths(&blind);
    assert!(sent.is_subset(&allowed), "{:?}", sent.difference(&allowed));
    let keys = |value: &Value| -> BTreeSet<String> {
        value.as_object().unwrap().keys().cloned().collect()
    };
    let listed =
        |keys: &[&str]| -> BTreeSet<String> { keys.iter().map(|k| k.to_string()).collect() };
    assert_eq!(keys(&blind), listed(BLIND_REPLY_KEYS));
    assert_eq!(keys(&list_after.json()), listed(LIST_REPLY_KEYS));
    assert_eq!(keys(&list_after.json()["items"][0]), listed(LIST_ITEM_KEYS));
    assert_eq!(blind["pages"][0]["title"], "The Kettle");
    let shown = json!({ "status": "shown", "text": "Kettle is old." });
    assert_eq!(blind["passagesFor"][0]["state"], shown);

    // B's own verdict reveals it all.
    let revealed = w.read_and_judge(&id, b, "wrong", false).await;
    assert_eq!(revealed.status, 200, "{}", revealed.text);
    assert_eq!(revealed.face(), w.get(&path, b).await.face());
    for hint in [CANARY, "0.8125", "0.375", ":90917", "\"D4\"", &hex(a)] {
        assert!(revealed.text.contains(hint), "{hint} is what to look for");
    }
    let revealed = revealed.json();
    assert_eq!(revealed["view"], "revealed");
    assert_eq!(revealed["findings"][0]["method"]["name"], CANARY);
    assert_eq!(revealed["findings"][0]["finding"]["score"], SCORE);
    let verdicts = revealed["verdicts"].as_array().unwrap();
    assert_eq!(verdicts.len(), 3);
    let own: Vec<_> = verdicts.iter().filter(|v| v["own"] == true).collect();
    assert_eq!(own.len(), 1);
    assert_eq!(own[0]["author"], hex(b));
    // The list stays blind for everybody.
    assert_eq!(w.get("/api/candidates", b).await.text, list_before.text);
}

#[actix_web::test]
async fn a_blind_verdict_is_given_once_and_then_revised() {
    let w = world().await;
    let (id, candidate) = kettle();
    w.load(&bundle("g1", true, vec![candidate])).await;
    let who = &w.editor;
    let early = w.read_and_judge(&id, who, "wrong", true).await;
    early.is(409, "nothing-to-revise");
    let first = w.read_and_judge(&id, who, "wrong", false).await;
    assert_eq!(first.status, 200, "{}", first.text);
    let second = w.read_and_judge(&id, who, "cannot-tell", false).await;
    second.is(409, "already-given");
    let revised = w.read_and_judge(&id, who, "worth-pursuing", true).await;
    assert_eq!(revised.status, 200, "{}", revised.text);
    let said: Vec<(Value, Value)> = revised.json()["verdicts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| (v["verdict"].clone(), v["revision"].clone()))
        .collect();
    let expected = [
        (json!("wrong"), json!(false)),
        (json!("worth-pursuing"), json!(true)),
    ];
    assert_eq!(said, expected);
}

/// A run is loaded between reading a question and judging it.
#[actix_web::test]
async fn a_verdict_on_evidence_that_was_replaced_is_refused_with_the_new_evidence() {
    let w = world().await;
    let (id, candidate) = kettle();
    let question = candidate.question.clone();
    w.load(&bundle("g1", true, vec![candidate])).await;
    let path = format!("/api/candidates/{id}");
    let old = w.get(&path, &w.editor).await.json()["basis"].clone();

    let tray = public("Tray", "Tray is old.");
    let evidence = Evidence {
        passages_for: vec![passage("Tray", &tray, "Tray is old.")],
        ..Default::default()
    };
    w.load(&bundle("g2", true, vec![found(question, evidence)]))
        .await;
    let body = json!({ "verdict": "wrong", "basis": old });
    let refused = w.judge(&id, &w.editor, body.clone()).await;
    assert_eq!(refused.status, 409);
    let refused = refused.json();
    assert_eq!(refused["error"], "basis-changed");
    let now = w.get(&path, &w.editor).await.json();
    assert_eq!(now["view"], "blind", "nothing was stored");
    assert_ne!(now["basis"], old);
    let mut expected = now.clone();
    expected.as_object_mut().unwrap().remove("view");
    assert_eq!(refused["candidate"], expected);
    assert!(!refused.to_string().contains(CANARY));

    let body = json!({ "verdict": "wrong", "basis": now["basis"] });
    let given = w.judge(&id, &w.editor, body).await;
    assert_eq!(given.json()["view"], "revealed", "{}", given.text);
    // Also to one who has judged, a conflict shows the blind form.
    let body = json!({ "verdict": "wrong", "basis": old, "revision": true });
    let refused = w.judge(&id, &w.editor, body).await;
    assert_eq!(refused.json()["error"], "basis-changed");
    assert!(!refused.text.contains(CANARY));
}

#[actix_web::test]
async fn the_body_must_be_signed_and_understood() {
    let w = world().await;
    let (id, candidate) = kettle();
    w.load(&bundle("g1", true, vec![candidate])).await;
    let path = format!("/api/candidates/{id}/verdicts");
    let seen = w.get(&format!("/api/candidates/{id}"), &w.editor).await;
    let basis = seen.json()["basis"].clone();
    let good = json!({ "verdict": "wrong", "basis": basis });
    let how = ("POST", path.as_str());
    let sign = Sign::WithoutBody(&w.editor);
    let refused = w.ask(true, how, sign, &good.to_string()).await;
    refused.is(401, "body-not-signed");
    let runs = ("POST", "/api/candidates/runs");
    let refused = w.ask(true, runs, Sign::WithoutBody(&w.admin), "{}").await;
    refused.is(401, "body-not-signed");

    for bad in [
        json!({ "verdict": "wrong" }),
        json!({ "verdict": CANARY, "basis": basis }),
        json!({ "verdict": "wrong", "basis": CANARY }),
        json!({ "verdict": "wrong", "basis": basis, "room": CANARY }),
        json!([]),
    ] {
        w.judge(&id, &w.editor, bad).await.is(422, "not-understood");
    }
    let long = json!({ "verdict": "wrong", "basis": basis, "x": "x".repeat(5000) });
    w.judge(&id, &w.editor, long).await.is(413, "too-large");
    // What is not there is not there, whatever the body.
    let gone = id_of(&link("Tray", "Spoon"));
    for other in [gone.as_str(), CANARY] {
        let reply = w.judge(other, &w.editor, json!([])).await;
        assert_eq!(
            (reply.status, reply.text.as_str()),
            (StatusCode::NOT_FOUND, "")
        );
    }
}

/// A verdict names a room only if its author is in that room, and the reply does not name it.
#[actix_web::test]
async fn a_verdict_says_it_was_given_in_a_room_only_of_somebody_who_is_there() {
    let w = world().await;
    let (id, candidate) = kettle();
    w.load(&bundle("g1", true, vec![candidate])).await;
    let seen = w.get(&format!("/api/candidates/{id}"), &w.editor).await;
    let body = |room: &str, revision: bool| {
        json!({
            "verdict": "wrong", "basis": seen.json()["basis"], "room": room, "revision": revision,
        })
    };
    let refused = |reply: Reply| reply.is(403, "not-in-room");

    // No such room, somebody else's, another one, and one just left.
    let shouted = OPEN_ROOM.to_uppercase();
    refused(w.judge(&id, &w.editor, body(OPEN_ROOM, false)).await);
    let other = w.enter(OPEN_ROOM, &w.admin).await;
    refused(w.judge(&id, &w.editor, body(OPEN_ROOM, false)).await);
    let own = w.enter(OPEN_ROOM, &w.editor).await;
    refused(w.judge(&id, &w.editor, body(PRIVATE_ROOM, false)).await);
    let reply = w.judge(&id, &w.editor, body(&shouted, false)).await;
    reply.is(422, "not-understood");
    own.leaves().await;
    refused(w.judge(&id, &w.editor, body(OPEN_ROOM, false)).await);
    // In a private room whose list has nobody on it any more.
    let _put_out_soon = w.enter(PRIVATE_ROOM, &w.editor).await;
    refused(w.judge(&id, &w.editor, body(PRIVATE_ROOM, false)).await);
    let still = w.get(&format!("/api/candidates/{id}"), &w.editor).await;
    assert_eq!(still.json()["view"], "blind", "nothing was stored");

    let _own = w.enter(OPEN_ROOM, &w.editor).await;
    let given = w.judge(&id, &w.editor, body(OPEN_ROOM, false)).await;
    let first = &given.json()["verdicts"][0];
    assert_eq!(first["inRoom"], true, "{}", given.text);
    assert!(!given.text.contains(OPEN_ROOM));

    // A headset is in the room with its own key, and that stands for its person.
    let wearer = someone(UserRole::Editor).await;
    let headset = w.headset_of(&wearer).await;
    let roles = roles().await;
    let device = hex(&headset);
    roles.set(&device, UserRole::Viewer, None).await.unwrap();
    refused(w.judge(&id, &headset, body(OPEN_ROOM, false)).await);
    let _worn = w.enter(OPEN_ROOM, &headset).await;
    let given = w.judge(&id, &headset, body(OPEN_ROOM, false)).await;
    let verdicts = given.json()["verdicts"].clone();
    let own = verdicts
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["own"] == true);
    assert_eq!(own.unwrap()["inRoom"], true, "{}", given.text);
    drop(other);
}

/// T29 with the server's own rule: a room may tell Editors, and the headsets paired with them, of a
/// question that everybody may see who has not judged it.
#[actix_web::test]
async fn a_room_may_tell_only_editors_of_only_what_anybody_may_be_asked() {
    let w = world().await;
    let (id, candidate) = kettle();
    let ben = someone(UserRole::Editor).await;
    let viewer = someone(UserRole::Viewer).await;
    let stranger = Keys::generate();
    let headset = w.headset_of(&ben).await;
    let viewers_headset = w.headset_of(&viewer).await;
    let who = [
        &w.editor,
        &w.admin,
        &ben,
        &headset,
        &viewer,
        &stranger,
        &viewers_headset,
        &w.server,
    ];
    let editors = [true, true, true, true, false, false, false, false];
    let nobody = [false; 8];

    assert_eq!(w.told_of(&id, &who).await, nobody, "not found by a run");
    w.load(&bundle("g1", true, vec![candidate.clone()])).await;
    assert_eq!(w.told_of(&id, &who).await, editors);
    for other in [CANARY, "", id_of(&link("Tray", "Spoon")).as_str()] {
        assert_eq!(w.told_of(other, &who).await, nobody, "{other}");
    }

    // A page of it turns private.
    let path = w.dir.path().join("knowledge/Teapot.md");
    let was = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, was.replace("public: true", "public: false")).unwrap();
    assert_eq!(w.told_of(&id, &who).await, nobody);
    std::fs::write(&path, was).unwrap();
    assert_eq!(w.told_of(&id, &who).await, editors);

    // The newest run does not find it. Whoever has judged it goes on seeing it, so to pass it on
    // would tell that its holder has given a verdict, and be refused to those who have not.
    let given = w.read_and_judge(&id, &w.editor, "wrong", false).await;
    assert_eq!(given.status, 200, "{}", given.text);
    assert_eq!(w.told_of(&id, &who).await, editors);
    let other = found(link("Tray", "Spoon"), Evidence::default());
    w.load(&bundle("g2", true, vec![other])).await;
    let mine = w.get(&format!("/api/candidates/{id}"), &w.editor).await;
    assert_eq!(mine.status, 200, "{}", mine.text);
    assert_eq!(w.told_of(&id, &who).await, nobody);
}

/// Second look at pull request 228: what changed while a look waited for the corpus, to list it or
/// to give a file, was told all the same.
#[actix_web::test]
async fn a_look_that_takes_long_goes_by_what_is_so_at_its_end() {
    for (what, waits_for) in [("listing", 0), ("a file", 1)] {
        let w = world().await;
        let (id, candidate) = kettle();
        w.load(&bundle("g1", true, vec![candidate.clone()])).await;
        let ben = someone(UserRole::Editor).await;
        let who = [&w.editor, &ben];
        let gate = [&w.vault.listing, &w.vault.fetching][waits_for];

        // Ben loses the role meanwhile.
        let shut = gate.shut.lock().await;
        let meanwhile = async {
            gate.somebody_comes().await;
            let store = roles().await;
            store.set(&hex(&ben), UserRole::Viewer, None).await.unwrap();
            drop(shut);
        };
        let (told, ()) = futures::join!(w.told_of(&id, &who), meanwhile);
        assert_eq!(told, [true, false], "{what}");

        // A newer run replaces the question meanwhile. The state is new, so nothing is listed yet.
        let (state, store, _) =
            state(&w.vault, &w.dir, &w.graph, &w.server, &w.present, false).await;
        store.mark_checked();
        let w = World {
            state: web::Data::new(state),
            store,
            ..w
        };
        let gate = [&w.vault.listing, &w.vault.fetching][waits_for];
        gate.came.store(0, Ordering::SeqCst);
        let shut = gate.shut.lock().await;
        let meanwhile = async {
            gate.somebody_comes().await;
            let other = found(link("Tray", "Spoon"), Evidence::default());
            w.load(&bundle("g2", true, vec![other])).await;
            drop(shut);
        };
        let who = [&w.editor];
        let (told, ()) = futures::join!(w.told_of(&id, &who), meanwhile);
        assert_eq!(told, [false], "{what}");
        let path = format!("/api/candidates/{id}");
        assert_eq!(w.get(&path, &w.editor).await.status, 404);
    }
}

/// T29: nothing of a verdict goes through a room, neither what it is nor that there is one.
#[actix_web::test]
async fn a_verdict_leaves_no_trace_in_the_room() {
    let w = world().await;
    let (id, candidate) = kettle();
    w.load(&bundle("g1", true, vec![candidate])).await;
    let viewer = someone(UserRole::Viewer).await;
    let holder = w.enter(OPEN_ROOM, &w.editor).await;
    let editor = w.enter(OPEN_ROOM, &w.admin).await;
    let outsider = w.enter(OPEN_ROOM, &viewer).await;
    actix_web::rt::time::sleep(ROUND).await;
    let before = outsider.told();
    holder.shows(Some(&id)).await;
    let told = editor.told();
    assert!(told.last().unwrap().contains(&id), "{told:?}");

    let seen = w.get(&format!("/api/candidates/{id}"), &w.editor).await;
    let body = json!({
        "verdict": "wrong", "basis": seen.json()["basis"], "room": OPEN_ROOM,
    });
    let given = w.judge(&id, &w.editor, body).await;
    assert!(given.text.contains(CANARY), "{}", given.text);
    let revised = w
        .read_and_judge(&id, &w.editor, "worth-pursuing", true)
        .await;
    assert_eq!(revised.status, 200, "{}", revised.text);
    actix_web::rt::time::sleep(2 * ROUND).await;
    assert_eq!(editor.told(), told, "not one frame more");
    assert!(!told.concat().contains(CANARY));
    assert_eq!(outsider.told(), before);

    // The question is closed, and the room is told that.
    holder.shows(None).await;
    let last = editor.told().pop().unwrap();
    assert!(!last.contains("candidate"), "{last}");
    assert_eq!(outsider.told(), before);
}

#[actix_web::test]
async fn a_refused_bundle_gets_a_code_and_none_of_its_text() {
    let w = world().await;
    let good = bundle("g1", true, vec![kettle().1]).to_json().unwrap();
    let digested = |content: &str| {
        let digest = Sha256Digest::of(content.as_bytes());
        format!("{{\"digest\":\"{digest}\",\"content\":{content}}}")
    };
    let content = good.split_once("\"content\":").unwrap().1;
    let content = &content[..content.len() - 1];
    assert_eq!(digested(content), good, "the way a bundle is written");
    let schema = format!("\"schema\":{BUNDLE_SCHEMA}");
    let not_made_up = bundle("g1", false, vec![kettle().1]).to_json().unwrap();
    for (text, code) in [
        (CANARY.to_string(), "bundle-unreadable"),
        (format!("{{\"{CANARY}\":1}}"), "bundle-unreadable"),
        (
            digested(&content.replacen("missing-link", CANARY, 1)),
            "bundle-unreadable",
        ),
        (
            digested(&content.replacen(&schema, "\"schema\":999", 1)),
            "bundle-schema",
        ),
        (good.replacen("0.8125", "0.5", 1), "bundle-digest"),
        (
            digested(&content.replacen("\"low\":0.125", "\"low\":7.5", 1)),
            "bundle-invalid",
        ),
        (not_made_up, "bundle-not-synthetic"),
    ] {
        assert_ne!(text, good, "{code}");
        let how = ("POST", "/api/candidates/runs");
        let refused = w.ask(true, how, Sign::By(&w.admin), &text).await;
        assert_eq!(refused.status, 422, "{code}");
        let refused = refused.json();
        assert_eq!(refused["error"], code);
        // Where it cannot be read, as numbers and a word from a fixed list.
        let at = refused.get("at");
        assert_eq!(at.is_some(), code == "bundle-unreadable", "{code}");
        assert!(at.is_none_or(|at| at["line"] == 1), "{at:?}");
        assert!(!refused.to_string().contains(CANARY));
    }
    assert_eq!(w.ids("", &w.editor).await, (vec![], false));
}

/// The owner's trial (ADR-2275) changes what may be loaded and nothing else. Without it the same
/// bundle is refused: `a_refused_bundle_gets_a_code_and_none_of_its_text`.
#[actix_web::test]
async fn in_the_owners_trial_a_real_bundle_is_loaded_and_kept_like_any_other() {
    let w = world_with_trial(true).await;
    // A page that is in the corpus and not public, and one that the graph has and the corpus not.
    w.write("Cellar", "---\npublic: false\n---\nHeld back.\n");
    w.show_in_graph(&["Kettle", "Teapot", "Tray", "Spoon", "Attic"])
        .await;
    let (id, candidate) = kettle();
    let other = found(link("Tray", "Spoon"), Evidence::default());
    let other_id = id_of(&other.question);
    let hidden = ["Cellar", "Attic"].map(|name| found(link("Kettle", name), Evidence::default()));
    let hidden_ids = hidden.each_ref().map(|c| id_of(&c.question));
    let all = [vec![candidate, other], hidden.to_vec()].concat();
    let real = bundle("g1", false, all);

    let how = ("POST", "/api/candidates/runs");
    let text = real.to_json().unwrap();
    let refused = w.ask(true, how, Sign::By(&w.editor), &text).await;
    refused.is(403, "admin-only");
    let headset = w.headset_of(&w.admin).await;
    let refused = w.ask(true, how, Sign::By(&headset), &text).await;
    refused.is(403, "own-key-only");
    w.load(&real).await;

    // What is not public is not served, and there is no sign of it.
    let mut both = vec![id.clone(), other_id.clone()];
    both.sort();
    assert_eq!(w.ids("", &w.editor).await, (both, false));
    let never = format!("/api/candidates/{}", id_of(&link("Tray", "Teapot")));
    let never = w.get(&never, &w.editor).await;
    assert_eq!(never.status, 404);
    for hidden in &hidden_ids {
        let path = format!("/api/candidates/{hidden}");
        assert_eq!(w.get(&path, &w.editor).await.face(), never.face());
    }

    // Every reply says that it is not made up, and is blind until the verdict.
    let path = format!("/api/candidates/{id}");
    let list = w.get("/api/candidates", &w.editor).await;
    let blind = w.get(&path, &w.editor).await;
    let items = list.json()["items"].as_array().unwrap().clone();
    assert!(items.iter().all(|item| item["synthetic"] == false));
    assert_eq!(blind.json()["view"], "blind");
    assert_eq!(blind.json()["synthetic"], false);
    assert!(!list.text.contains(CANARY) && !blind.text.contains(CANARY));
    let revealed = w.read_and_judge(&id, &w.editor, "wrong", false).await;
    assert_eq!(revealed.json()["view"], "revealed");
    assert_eq!(revealed.json()["synthetic"], false);
    assert!(revealed.text.contains(CANARY));
    assert_eq!(w.get(&path, &w.admin).await.json()["view"], "blind");

    // A page that turns private takes its question away at once, and the next sync erases it.
    w.write("Kettle", "---\npublic: false\n---\nKettle is old.\n");
    assert_eq!(w.get(&path, &w.editor).await.face(), never.face());
    assert_eq!(w.ids("", &w.editor).await, (vec![other_id.clone()], false));
    w.sync(&w.sync_service()).await;
    let db = rusqlite::Connection::open(w.dir.path().join(CANDIDATES_DB)).unwrap();
    let mut ids = db.prepare("SELECT id FROM candidates").unwrap();
    let left = ids.query_map([], |row| row.get(0)).unwrap();
    let left: Vec<String> = left.collect::<Result<_, _>>().unwrap();
    assert_eq!(left, [other_id]);
}

/// Between two syncs the graph still has the page as public.
#[actix_web::test]
async fn a_page_that_turned_private_or_changed_since() {
    let w = world().await;
    let (id, candidate) = kettle();
    let other = found(link("Tray", "Spoon"), Evidence::default());
    let other_id = id_of(&other.question);
    w.load(&bundle("g1", true, vec![candidate, other])).await;
    let path = format!("/api/candidates/{id}");
    assert_eq!(w.ids("", &w.editor).await.0.len(), 2);
    let basis = w.get(&path, &w.editor).await.json()["basis"].clone();

    w.write("Kettle", &public("Kettle", "Something new."));
    let changed = w.get(&path, &w.editor).await;
    let state = &changed.json()["passagesFor"][0]["state"];
    assert_eq!(*state, json!({ "status": "page-changed" }));
    assert!(!changed.text.contains("Something new"));

    let private = "---\npublic: false\n---\nKettle is old.\n";
    w.write("Kettle", private);
    let never = format!("/api/candidates/{}", id_of(&link("Tray", "Teapot")));
    let never = w.get(&never, &w.editor).await;
    assert_eq!(w.get(&path, &w.editor).await.face(), never.face());
    assert_eq!(never.status, 404);
    let draft = w.get(&format!("{path}/proposal"), &w.editor).await;
    assert_eq!(draft.face(), never.face());
    let body = json!({ "verdict": "wrong", "basis": basis });
    let judged = w.judge(&id, &w.editor, body).await;
    assert_eq!(judged.status, 404);
    // Also for one who has judged it there is no 409 and no 200.
    w.write("Kettle", &public("Kettle", "Kettle is old."));
    w.read_and_judge(&id, &w.admin, "wrong", false).await;
    w.write("Kettle", private);
    for revision in [false, true] {
        let body = json!({ "verdict": "wrong", "basis": basis, "revision": revision });
        let judged = w.judge(&id, &w.admin, body).await;
        assert_eq!(judged.status, 404, "{}", judged.text);
        assert!(judged.text.is_empty());
    }
    // Not in the list, and no sign of it: a page of one is the last page.
    let left = (vec![other_id], false);
    assert_eq!(w.ids("", &w.editor).await, left);
    assert_eq!(w.ids("?limit=1", &w.editor).await, left);

    // Public again, and withdrawn in the graph this time.
    w.write("Kettle", &public("Kettle", "Kettle is old."));
    assert_eq!(w.get(&path, &w.editor).await.status, 200);
    w.show_in_graph(&["Teapot", "Tray", "Spoon"]).await;
    assert_eq!(w.get(&path, &w.editor).await.face(), never.face());
    assert_eq!(w.ids("", &w.editor).await, left);
}

#[actix_web::test]
async fn the_list_goes_on_after_an_entry_whatever_is_loaded_meanwhile() {
    let names: Vec<String> = (0..12).map(|i| format!("Cup {i}")).collect();
    let files: Vec<(String, String)> = names
        .iter()
        .map(|name| (name.clone(), public(name, "A cup.")))
        .collect();
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (&**n, &**t)).collect();
    let w = World::new(&files).await;
    let cups = |range: std::ops::Range<usize>| -> Vec<BundleCandidate> {
        let pair = |i: usize| link(&names[i], &names[i + 1]);
        range.map(|i| found(pair(i), Evidence::default())).collect()
    };
    let mut expected: Vec<String> = cups(0..6).iter().map(|c| id_of(&c.question)).collect();
    expected.sort();
    w.load(&bundle("g1", true, cups(0..6))).await;
    assert_eq!(w.ids("", &w.editor).await, (expected.clone(), false));

    let (first, more) = w.ids("?limit=2", &w.editor).await;
    assert_eq!((first.as_slice(), more), (&expected[..2], true));
    // Judged ones stay where they are, and more are loaded.
    w.read_and_judge(&expected[3], &w.editor, "wrong", false)
        .await;
    w.load(&bundle("g1", true, cups(0..11))).await;
    let mut all: Vec<String> = cups(0..11).iter().map(|c| id_of(&c.question)).collect();
    all.sort();
    let mut walked = first.clone();
    let mut more = true;
    while more {
        let query = format!("?limit=3&after={}", walked.last().unwrap());
        let (next, goes_on) = w.ids(&query, &w.editor).await;
        assert!(!next.is_empty());
        walked.extend(next);
        more = goes_on;
    }
    let after = |id: &&String| **id > first[1];
    let rest: Vec<String> = all.iter().filter(after).cloned().collect();
    assert_eq!(walked[..2], first);
    assert_eq!(walked[2..], rest, "nothing twice and nothing left out");

    for bad in ["?limit=0", "?limit=x", "?after=x", "?limit=-1"] {
        let reply = w.get(&format!("/api/candidates{bad}"), &w.editor).await;
        reply.is(422, "not-understood");
    }
    // More than the most is the most.
    assert_eq!(w.ids("?limit=100000", &w.editor).await, (all, false));
}

/// No read says anything about the candidate `id`, or whether another one exists.
async fn unavailable(w: &World, id: &str) {
    let path = format!("/api/candidates/{id}");
    for path in [
        "/api/candidates",
        &path,
        &format!("{path}/proposal"),
        "/api/candidates/urn:visionclaw:candidate:sha256-12-0123456789ab",
    ] {
        w.get(path, &w.editor).await.is(503, "unavailable");
    }
    let judged = w.judge(id, &w.editor, json!({})).await;
    judged.is(503, "unavailable");
}

async fn cannot_load(w: &World) {
    let run = bundle("g2", true, vec![kettle().1]).to_json().unwrap();
    let how = ("POST", "/api/candidates/runs");
    let reply = w.ask(true, how, Sign::By(&w.admin), &run).await;
    reply.is(503, "unavailable");
}

#[actix_web::test]
async fn while_the_server_cannot_tell_it_says_nothing() {
    let mut w = world().await;
    let (id, candidate) = kettle();
    w.load(&bundle("g1", true, vec![candidate])).await;
    let path = format!("/api/candidates/{id}");

    // The graph has no pages.
    w.show_in_graph(&[]).await;
    unavailable(&w, &id).await;
    cannot_load(&w).await;
    w.show_in_graph(&["Kettle", "Teapot"]).await;
    assert_eq!(w.get(&path, &w.editor).await.status, 200);

    // The record of unpublished pages cannot be read.
    let rename = |from: &str, to: &str| format!("ALTER TABLE {from} RENAME TO {to};");
    w.sql("settings.sqlite3", &rename("withheld_pages", "put_away"));
    unavailable(&w, &id).await;
    cannot_load(&w).await;
    w.sql("settings.sqlite3", &rename("put_away", "withheld_pages"));
    assert_eq!(w.get(&path, &w.editor).await.status, 200);

    // The roster cannot be read, so nobody can tell an agent from a person.
    let roster = w.dir.path().join("ontology/attribution.yaml");
    std::fs::create_dir_all(roster.parent().unwrap()).unwrap();
    std::fs::write(&roster, "principals: [unclosed").unwrap();
    unavailable(&w, &id).await;
    std::fs::remove_file(&roster).unwrap();

    // The corpus cannot be read.
    let (there, away) = (w.dir.path().join("knowledge"), w.dir.path().join("away"));
    std::fs::rename(&there, &away).unwrap();
    w.get(&path, &w.editor).await.is(503, "unavailable");
    std::fs::rename(&away, &there).unwrap();
    assert_eq!(w.get(&path, &w.editor).await.status, 200);

    // The graph does not answer.
    let (pages, client) = (
        w.pages.clone(),
        visionclaw_server::actors::ClientCoordinatorActor::new(),
    );
    let stopped = GraphServiceSupervisor::create(|ctx| {
        ctx.stop();
        GraphServiceSupervisor::new(pages, client.start())
    });
    let (state, store, _) = state(&w.vault, &w.dir, &stopped, &w.server, &w.present, false).await;
    store.mark_checked();
    w.state = web::Data::new(state);
    unavailable(&w, &id).await;
    cannot_load(&w).await;
}

/// Review of S2, M4: an old copy of the stores may have been put back, and only a sync finds out.
#[actix_web::test]
async fn before_the_first_sync_has_finished_every_route_says_it_cannot_tell() {
    let mut w = world().await;
    let (id, candidate) = kettle();
    w.load(&bundle("g1", true, vec![candidate])).await;
    let (state, store, _) = state(&w.vault, &w.dir, &w.graph, &w.server, &w.present, false).await;
    w.state = web::Data::new(state);
    let viewer = someone(UserRole::Viewer).await;
    for (method, path) in routes(&id) {
        let how = (method, path.as_str());
        let reply = w.ask(true, how, Sign::By(&w.admin), "").await;
        reply.is(503, "unavailable");
    }
    let [_, writes] = w
        .finds_nothing(true, &paths(&id), "a viewer", Sign::By(&viewer))
        .await;
    assert_eq!(writes, [403].into());
    store.mark_checked();
    assert_eq!(w.ids("", &w.editor).await, (vec![id], false));
}

/// What was listed while a folder was locked hid every question for up to 30 s, also after the folder
/// was open again and a sync had seen the whole corpus. Two checks of
/// `scripts/co-analysis-acceptance.sh` failed on the owner's workstation. That this was the cause was
/// reproduced here on fast storage, where the sync takes less than 30 s, and confirmed by timing on
/// the workstation on 1 January 2027, where that sync takes about 20 s.
#[cfg(unix)]
#[actix_web::test]
async fn once_a_locked_folder_is_open_again_the_questions_are_back() {
    use std::os::unix::fs::PermissionsExt;
    let w = world().await;
    let root = w.dir.path();
    // Neither base path is ever without a page.
    std::fs::create_dir(root.join("working")).unwrap();
    std::fs::write(root.join("working/Cloth.md"), public("Cloth", "Old.")).unwrap();
    let service = w.sync_service();
    w.sync(&service).await;
    let (id, candidate) = kettle();
    let other = found(link("Tray", "Spoon"), Evidence::default());
    w.load(&bundle("g1", true, vec![candidate, other])).await;
    w.read_and_judge(&id, &w.editor, "worth-pursuing", false)
        .await;
    let path = format!("/api/candidates/{id}");
    let before = w.get(&path, &w.editor).await;
    let listed = w.ids("", &w.editor).await;
    assert_eq!((before.status.as_u16(), listed.0.len()), (200, 2));

    let locked = root.join("knowledge/locked");
    std::fs::create_dir(&locked).unwrap();
    let allow = |mode| {
        let mode = std::fs::Permissions::from_mode(mode);
        std::fs::set_permissions(&locked, mode).unwrap();
    };
    let (file, aside) = (root.join("knowledge/Kettle.md"), root.join("aside"));
    std::fs::rename(&file, &aside).unwrap();
    allow(0o000);
    if std::fs::read_dir(&locked).is_ok() {
        return; // The super-user sees everything, and then there is nothing to test.
    }
    w.sync(&service).await;
    // Asked again and again, also with a new listing each time: hidden, and never erased.
    for _ in 0..3 {
        assert_eq!(w.get(&path, &w.editor).await.status, 404);
        assert_eq!(w.ids("", &w.editor).await, (vec![], false));
        actix_web::rt::time::sleep(std::time::Duration::from_millis(1100)).await;
    }
    w.sync(&service).await;
    assert_eq!(w.get(&path, &w.editor).await.status, 404);
    let since = std::time::Instant::now();
    allow(0o755);
    std::fs::rename(&aside, &file).unwrap();
    w.sync(&service).await;
    actix_web::rt::time::sleep(std::time::Duration::from_millis(1100)).await;

    let after = w.get(&path, &w.editor).await;
    let took = since.elapsed();
    assert!(took.as_secs() < 25, "too slow to tell anything: {took:?}");
    assert_eq!(after.face(), before.face(), "{took:?} after the listing");
    assert_eq!(w.ids("", &w.editor).await, listed);

    // The same sync erases what is gone once the corpus can be seen whole.
    std::fs::remove_file(&file).unwrap();
    w.sync(&service).await;
    let id = id.parse::<CandidateId>().unwrap();
    assert!(w.store.found_now(&id).await.unwrap().is_none());
}

/// Review of S2, minor 13: what a sync finds private meanwhile would still be written.
#[actix_web::test]
async fn nothing_is_loaded_while_a_sync_runs() {
    let w = world().await;
    let run = bundle("g1", true, vec![kettle().1]);
    let how = ("POST", "/api/candidates/runs");
    let turn = w.record.sync_turn.lock().await;
    let text = run.to_json().unwrap();
    let refused = w.ask(true, how, Sign::By(&w.admin), &text).await;
    refused.is(503, "unavailable");
    drop(turn);
    w.load(&run).await;
    assert!(w.store.is_checked());
    assert_eq!(w.ids("", &w.editor).await.0.len(), 1);
}

#[actix_web::test]
async fn whoever_erases_their_verdicts_is_blind_again() {
    let w = world().await;
    let (id, candidate) = kettle();
    w.load(&bundle("g1", true, vec![candidate])).await;
    let path = format!("/api/candidates/{id}");
    let other = someone(UserRole::Editor).await;
    for who in [&w.editor, &other] {
        let given = w.read_and_judge(&id, who, "wrong", false).await;
        assert_eq!(given.status, 200, "{}", given.text);
    }
    let mine = ("DELETE", "/api/candidates/verdicts/mine");
    for _ in 0..2 {
        let reply = w.ask(true, mine, Sign::By(&w.editor), "").await;
        assert_eq!((reply.status.as_u16(), reply.text.as_str()), (204, ""));
        assert_eq!(w.get(&path, &w.editor).await.json()["view"], "blind");
    }
    let seen = w.get(&path, &other).await;
    assert_eq!(seen.json()["verdictRemoved"], true);
    assert!(!seen.text.contains(&hex(&w.editor)));

    // An administrator, for one who cannot sign any more.
    for bad in ["", "{}", r#"{"person":"ada"}"#] {
        let reply = w.ask(true, ERASE, Sign::By(&w.admin), bad).await;
        assert!([401, 422].contains(&reply.status.as_u16()), "{bad}");
        assert!(!reply.text.contains("ada"));
    }
    let body = json!({ "person": hex(&other) }).to_string();
    let unsigned = w.ask(true, ERASE, Sign::WithoutBody(&w.admin), &body).await;
    unsigned.is(401, "body-not-signed");
    // The key in the address, where a log would keep it, is no route.
    let in_path = format!("/api/candidates/verdicts/{}", hex(&other));
    let reply = w
        .ask(true, ("DELETE", &in_path), Sign::By(&w.admin), "")
        .await;
    assert_eq!((reply.status.as_u16(), reply.text.as_str()), (404, ""));
    assert_eq!(w.get(&path, &other).await.json()["view"], "revealed");
    let reply = w.ask(true, ERASE, Sign::By(&w.admin), &body).await;
    assert_eq!(reply.status, 204, "{}", reply.text);
    assert_eq!(w.get(&path, &other).await.json()["view"], "blind");
}

/// S5. What it gives is input for `vault propose` (`crates/vault/tests/candidate_draft.rs` feeds
/// it to the real one), and nothing is proposed by asking.
#[actix_web::test]
async fn a_draft_needs_a_verdict_and_cites_only_a_reference() {
    let w = world().await;
    let (id, candidate) = kettle();
    let question = candidate.question.clone();
    w.load(&bundle("g1", true, vec![candidate])).await;
    let path = format!("/api/candidates/{id}/proposal");
    let who = &w.editor;
    w.get(&path, who).await.is(409, "not-worth-pursuing");
    w.read_and_judge(&id, who, "worth-pursuing", false).await;
    let first = w.get(&path, who).await;
    assert_eq!(first.status, 200, "{}", first.text);
    let draft: ProposalDraft = serde_json::from_str(&first.text).unwrap();
    assert_eq!(draft, ProposalDraft::new(&question, &draft.reference));
    assert_eq!(draft.page.as_str(), "Kettle");
    assert_eq!(draft.reference.len(), 32);
    for hint in [&id, CANARY, "Teapot", "0.8125", &hex(who)] {
        assert!(!first.text.contains(hint), "{hint}");
    }
    assert_eq!(w.get(&path, who).await.text, first.text, "the same again");
    // The graph is what it was.
    let graph = w.pages.load_graph().await.unwrap();
    assert_eq!((graph.nodes.len(), graph.edges.len()), (4, 0));

    // Whoever has changed their mind gets none.
    w.read_and_judge(&id, who, "wrong", true).await;
    w.get(&path, who).await.is(409, "not-worth-pursuing");
}

/// Final review, J2: one page or row at fault takes its own question away and no other.
#[actix_web::test]
async fn one_unreadable_page_or_row_does_not_take_the_list_away() {
    let w = world().await;
    let (id, candidate) = kettle();
    let other = found(link("Tray", "Spoon"), Evidence::default());
    let other_id = id_of(&other.question);
    w.load(&bundle("g1", true, vec![candidate, other])).await;
    let path = format!("/api/candidates/{id}");
    let never = format!("/api/candidates/{}", id_of(&link("Tray", "Teapot")));
    let never = w.get(&never, &w.editor).await;
    assert_eq!(never.status, 404);
    let both = w.ids("", &w.editor).await;
    assert_eq!(both.0.len(), 2);
    let left = (vec![other_id], false);

    let file = w.dir.path().join("knowledge/Kettle.md");
    std::fs::write(&file, [0xff, 0xfe]).unwrap();
    assert_eq!(w.ids("", &w.editor).await, left);
    assert_eq!(w.ids("?limit=1", &w.editor).await, left);
    assert_eq!(w.get(&path, &w.editor).await.face(), never.face());
    w.write("Kettle", &public("Kettle", "Kettle is old."));
    assert_eq!(w.ids("", &w.editor).await, both);

    w.sql(
        CANDIDATES_DB,
        &format!("UPDATE candidates SET question = '[]' WHERE id = '{id}';"),
    );
    assert_eq!(w.ids("", &w.editor).await, left);
    assert_eq!(w.ids("?limit=1", &w.editor).await, left);
    assert_eq!(w.get(&path, &w.editor).await.face(), never.face());
}

/// Final review, J2: a question from before a change of the list of symmetric relations is
/// answered, judged and drafted as it was.
#[actix_web::test]
async fn a_question_outlives_a_change_of_the_symmetric_relations() {
    let w = world().await;
    let part_of = Relation::named(RelationName::new("part-of").unwrap());
    let question = Question::missing_link(page("Kettle"), page("Teapot"), part_of).unwrap();
    let id = id_of(&question);
    w.load(&bundle(
        "g1",
        true,
        vec![found(question, Evidence::default())],
    ))
    .await;
    // As a version wrote it that had the relation on its list.
    w.sql(
        CANDIDATES_DB,
        "UPDATE candidates SET question = replace(question, '\"symmetric\":false', '\"symmetric\":true');",
    );
    assert_eq!(w.ids("", &w.editor).await, (vec![id.clone()], false));
    let blind = w.get(&format!("/api/candidates/{id}"), &w.editor).await;
    assert_eq!(blind.json()["question"]["relation"]["symmetric"], true);
    let given = w
        .read_and_judge(&id, &w.editor, "worth-pursuing", false)
        .await;
    assert_eq!(given.status, 200, "{}", given.text);
    let draft = format!("/api/candidates/{id}/proposal");
    assert_eq!(w.get(&draft, &w.editor).await.status, 200);
}

/// Final review, m3: taking back what one has said needs one's key and nothing else.
#[actix_web::test]
async fn whoever_has_lost_the_role_can_still_erase_their_own_verdicts() {
    let mut w = world().await;
    let (id, candidate) = kettle();
    w.load(&bundle("g1", true, vec![candidate])).await;
    let path = format!("/api/candidates/{id}");
    let mine = ("DELETE", "/api/candidates/verdicts/mine");
    let unknown = ("DELETE", "/api/candidatez/verdicts/mine");
    let count = |w: &World| -> u32 {
        let db = rusqlite::Connection::open(w.dir.path().join(CANDIDATES_DB)).unwrap();
        db.query_row("SELECT count(*) FROM verdicts", [], |r| r.get(0))
            .unwrap()
    };

    for left in ["a viewer", "no stored role", "an instrument on the roster"] {
        let who = someone(UserRole::Editor).await;
        w.read_and_judge(&id, &who, "wrong", false).await;
        w.read_and_judge(&id, &w.editor, "wrong", false).await;
        assert_eq!(count(&w), 2);
        match left {
            "a viewer" => {
                let set = roles().await;
                set.set(&hex(&who), UserRole::Viewer, None).await.unwrap();
            }
            "no stored role" => {
                let owner = hex(&someone(UserRole::Owner).await);
                let owner = CallerAuthority::new(&owner, false, UserRole::Owner);
                let (store, key) = (roles().await, hex(&who));
                let removed = store.remove_checked(&key, false, &owner).await;
                assert!(removed.unwrap().had_explicit_role);
            }
            _ => {
                let roster = format!(
                    "generators:\n  - did: did:nostr:{}\n    label: x\n    kind: agent\n    principal: did:nostr:{}\n",
                    hex(&who),
                    hex(&w.editor),
                );
                std::fs::create_dir_all(w.dir.path().join("ontology")).unwrap();
                std::fs::write(w.dir.path().join("ontology/attribution.yaml"), roster).unwrap();
            }
        }
        let sign = Sign::By(&who);
        assert_eq!(w.get(&path, &who).await.status, 404, "{left}");
        let reply = w.ask(true, mine, sign, "").await;
        assert_eq!((reply.status.as_u16(), &*reply.text), (204, ""), "{left}");
        assert_eq!(count(&w), 1, "{left}: and only their own");
        // Then there is nothing of theirs, and the route is none for them.
        let reply = w.ask(true, mine, sign, "").await;
        let other = w.ask(true, unknown, sign, "").await;
        assert_eq!(reply.face(), other.face(), "{left}");
        w.ask(true, mine, Sign::By(&w.editor), "").await;
    }

    // Nor does it wait for the first sync, as everything else does.
    w.read_and_judge(&id, &w.editor, "wrong", false).await;
    let (state, _, _) = state(&w.vault, &w.dir, &w.graph, &w.server, &w.present, false).await;
    w.state = web::Data::new(state);
    w.get(&path, &w.editor).await.is(503, "unavailable");
    let reply = w.ask(true, mine, Sign::By(&w.editor), "").await;
    assert_eq!(reply.status, 204, "{}", reply.text);
    assert_eq!(count(&w), 0);
}

/// ADR-2233: the key of a paired headset reads and judges as its person, and does no more.
#[actix_web::test]
async fn the_key_of_a_headset_neither_erases_nor_administers() {
    let w = world().await;
    let (id, candidate) = kettle();
    let run = bundle("g1", true, vec![candidate]);
    let headset = w.headset_of(&w.admin).await;
    let text = run.to_json().unwrap();
    let load = ("POST", "/api/candidates/runs");
    let refused = w.ask(true, load, Sign::By(&headset), &text).await;
    refused.is(403, "own-key-only");
    assert_eq!(w.ids("", &w.admin).await, (vec![], false));
    w.load(&run).await;

    assert_eq!(w.ids("", &headset).await, (vec![id.clone()], false));
    for (verdict, revision) in [("wrong", false), ("worth-pursuing", true)] {
        let given = w.read_and_judge(&id, &headset, verdict, revision).await;
        assert_eq!(given.status, 200, "{}", given.text);
    }
    let path = format!("/api/candidates/{id}");
    let own = w.get(&path, &w.admin).await;
    assert_eq!(own.json()["verdicts"].as_array().unwrap().len(), 2);

    let mine = ("DELETE", "/api/candidates/verdicts/mine");
    let refused = w.ask(true, mine, Sign::By(&headset), "").await;
    refused.is(403, "own-key-only");
    let body = json!({ "person": hex(&w.admin) }).to_string();
    let refused = w.ask(true, ERASE, Sign::By(&headset), &body).await;
    refused.is(403, "own-key-only");
    // One of an Editor is not told more than the Editor.
    let of_editor = w.headset_of(&w.editor).await;
    for (how, body) in [(load, &text), (ERASE, &body)] {
        let refused = w.ask(true, how, Sign::By(&of_editor), body).await;
        refused.is(403, "admin-only");
    }
    assert_eq!(w.get(&path, &w.admin).await.text, own.text, "nothing went");

    let reply = w.ask(true, mine, Sign::By(&w.admin), "").await;
    assert_eq!(reply.status, 204);
    assert_eq!(w.get(&path, &headset).await.json()["view"], "blind");
}

/// A session key bound to a person (ADR-2205) does what their own key does.
#[actix_web::test]
async fn a_session_key_erases_and_administers_for_its_person() {
    let w = world().await;
    let session = w.session_key_of(&w.admin).await;
    let sign = Sign::Session(&session, &w.admin);
    let (id, candidate) = kettle();
    let run = bundle("g1", true, vec![candidate]).to_json().unwrap();
    let load = ("POST", "/api/candidates/runs");
    let reply = w.ask(true, load, sign, &run).await;
    assert_eq!(reply.status, 204, "{}", reply.text);
    let given = w.read_and_judge(&id, &w.admin, "wrong", false).await;
    assert_eq!(given.status, 200, "{}", given.text);
    let mine = ("DELETE", "/api/candidates/verdicts/mine");
    let reply = w.ask(true, mine, sign, "").await;
    assert_eq!(reply.status, 204, "{}", reply.text);
    let path = format!("/api/candidates/{id}");
    assert_eq!(w.get(&path, &w.admin).await.json()["view"], "blind");
}

/// Final review, m4. The limit counts a person and not a key, and nobody else learns of it.
#[actix_web::test]
async fn one_person_asks_only_so_often_on_all_their_devices() {
    /// As `LIMIT_REQUESTS` of the routes.
    const LIMIT: usize = 120;
    let w = world().await;
    let headset = w.headset_of(&w.editor).await;
    // One server for all of them: a new one for each would take longer than the minute.
    let app = server!(&w, true);
    let get = |path: &'static str, who: &Keys| {
        let request = signed(("GET", path), Sign::By(who), "").to_request();
        let sent = test::try_call_service(&app, request);
        async move { read_reply(sent.await).await }
    };
    let list = "/api/candidates";
    for i in 0..LIMIT {
        let who = if i % 2 == 0 { &w.editor } else { &headset };
        assert_eq!(get(list, who).await.status, 200, "request {i}");
    }
    for who in [&w.editor, &headset] {
        assert_eq!(get(list, who).await.status, 429);
    }
    assert_eq!(get(list, &w.admin).await.status, 200, "another person");
    // What is no route for them is answered as before, however often they ask.
    let unknown = get("/api/candidatez", &w.editor).await;
    let reply = get("/api/candidates/x/y/z", &w.editor).await;
    assert_eq!(reply.face(), unknown.face());
    let stranger = Keys::generate();
    for i in 0..=LIMIT {
        let reply = get(list, &stranger).await;
        assert_eq!(reply.face(), unknown.face(), "request {i}");
    }
}

/// Pages of the vault of [`a_question_does_not_hold_up_the_room`]. So many that any part of the look
/// that goes through the graph or the corpus is far over [`MORE_WORK`] if it runs on the room's own
/// thread. With 6,000 the walk through the graph alone took 3.8 ms and was not noticed.
const MANY_PAGES: usize = 24_000;
/// How long each part of it is measured. The room looks again every second.
const MEASURED: std::time::Duration = std::time::Duration::from_secs(8);
/// Poses a second of the headset that moves: under the 120 texts and poses that a session may send,
/// and enough for each of the room's 30 rounds a second to have a new one.
const POSES_A_SECOND: u64 = 90;
/// How much longer than without a question the thread of a room may work in one piece in the usual
/// second while there is one. The room looks every second, so what a look does on that thread is in
/// each. The walk through the graph alone was 12 ms and more there.
const MORE_WORK: std::time::Duration = std::time::Duration::from_millis(4);
/// The same for the longest piece of all, for what is done once and not at every look: the listing
/// took 127 ms and more on that thread. It is wider, because in some runs the kernel uses the thread
/// for 5 to 16 ms once. On a machine with more than one memory node it goes through the memory of a
/// process now and then (`kernel.numa_balancing`), on whichever thread has used enough processor time.
/// The room's thread has at about 0.5 s and again at about 1.0 s of its own work: in this test the first
/// falls where a question is shown and the second after it was taken back. It does as often in runs
/// where no question is ever shown (ADR-2282, point 7). It is less than the 33 ms between two rounds.
///
/// The gap that this leaves: work of 4 to 30 ms in fewer than half of the seconds would pass.
const MORE_WORK_ONCE: std::time::Duration = std::time::Duration::from_millis(30);
/// How much longer than without a question the usual second's longest pause may be, on the thread and
/// at a socket. It is more than [`MORE_WORK`], because the machine that tests run on has other work too.
const MORE_WAIT: std::time::Duration = std::time::Duration::from_millis(6);
/// The usual second's longest pause of the room's thread, and wait at a socket, above which a part
/// without a question tells that the machine is too busy to measure pauses. On a quiet one they are 3 and
/// 35 ms: the thread's timer has steps of a millisecond, and a round comes every 33 ms.
const BUSY_PAUSE: std::time::Duration = std::time::Duration::from_millis(3 + 6);
const BUSY_AT_SOCKET: std::time::Duration = std::time::Duration::from_millis(35 + 6);

/// One turn of a thread's loop: when it ended, how long it took, and how much of that the thread
/// was at work, which other programs on the machine do not change much.
#[derive(Clone, Copy)]
struct Turn {
    at: std::time::Instant,
    took: std::time::Duration,
    worked: std::time::Duration,
}

type Turns = Arc<std::sync::Mutex<Vec<Turn>>>;

/// The processor time that this thread has used.
fn work_of_this_thread() -> std::time::Duration {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `time` is a valid place for the answer, and the clock is one of every Linux.
    let done = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
    assert_eq!(done, 0);
    std::time::Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
}

/// From now on, note every turn of the thread that answers this.
async fn watch_this_thread(turns: web::Data<Turns>) -> &'static str {
    actix_web::rt::spawn(async move {
        let mut was = (std::time::Instant::now(), work_of_this_thread());
        loop {
            actix_web::rt::time::sleep(std::time::Duration::from_millis(1)).await;
            let now = (std::time::Instant::now(), work_of_this_thread());
            let turn = Turn {
                at: now.0,
                took: now.0 - was.0,
                worked: now.1 - was.1,
            };
            turns.lock().unwrap().push(turn);
            was = now;
        }
    });
    "watching"
}

/// What was measured in one part of the test, in milliseconds.
#[derive(Debug, Clone, Copy)]
struct Pauses {
    /// The longest piece of work of the room's thread.
    most_work: f64,
    /// The median of every second's longest piece of its work.
    usual_work: f64,
    /// Its longest pause, which any other program on the machine can stretch. For whoever reads the
    /// numbers.
    #[allow(dead_code, reason = "printed, and not judged")]
    longest: f64,
    /// The median of every second's longest pause.
    usual: f64,
    /// The median of every second's longest wait for a pose, at the socket of a Viewer.
    usual_at_socket: f64,
}

/// What the parts of a run say together.
#[derive(Debug, PartialEq)]
enum Verdict {
    NotHeldUp,
    HeldUp(String),
    /// Pauses were as long without a question, so they tell nothing of one.
    TooBusy,
}

impl Pauses {
    fn is_busy(&self) -> bool {
        let ms = |bound: std::time::Duration| bound.as_secs_f64() * 1e3;
        self.usual > ms(BUSY_PAUSE) || self.usual_at_socket > ms(BUSY_AT_SOCKET)
    }
}

/// Judge `parts` by the parts without a question `before` and `after` them.
///
/// Work is processor time of the thread, which other programs hardly change, so it counts on a busy
/// machine too. Pauses count only if the machine was quiet before and after.
fn judge(before: &Pauses, parts: &[(&str, Pauses)], after: &Pauses) -> Verdict {
    let over = |now: f64, without: f64, bound: std::time::Duration| {
        now - without >= bound.as_secs_f64() * 1e3
    };
    for (what, part) in parts {
        if over(part.usual_work, before.usual_work, MORE_WORK) {
            return Verdict::HeldUp(format!("{what}: works too long every second"));
        }
        if over(part.most_work, before.most_work, MORE_WORK_ONCE) {
            return Verdict::HeldUp(format!("{what}: works too long once"));
        }
    }
    if before.is_busy() || after.is_busy() {
        return Verdict::TooBusy;
    }
    for (what, part) in parts {
        if over(part.usual, after.usual, MORE_WAIT) {
            return Verdict::HeldUp(format!("{what}: pauses too long"));
        }
        if over(part.usual_at_socket, after.usual_at_socket, MORE_WAIT) {
            return Verdict::HeldUp(format!("{what}: poses come too late at a socket"));
        }
    }
    Verdict::NotHeldUp
}

/// The timing test once failed on a machine under heavy load, where the pauses were as long with a
/// Viewer's nothing as with a question.
#[actix_web::test]
async fn a_busy_machine_is_told_from_a_room_that_is_held_up() {
    let part = |usual_work, most_work, usual, usual_at_socket| Pauses {
        most_work,
        usual_work,
        longest: usual,
        usual,
        usual_at_socket,
    };
    let quiet = part(0.3, 0.5, 2.9, 34.7);
    // Of the run that failed.
    let slow = part(0.6, 9.7, 14.0, 35.1);
    let busy = part(0.3, 0.5, 17.1, 35.1);
    let is = |part, after| judge(&quiet, &[("a part", part)], after);
    assert_eq!(is(quiet, &quiet), Verdict::NotHeldUp);
    assert_eq!(is(slow, &busy), Verdict::TooBusy);
    assert_eq!(judge(&busy, &[("a part", slow)], &quiet), Verdict::TooBusy);
    let held_up = |part, after| matches!(is(part, after), Verdict::HeldUp(_));
    assert!(held_up(slow, &quiet));
    assert!(held_up(part(0.3, 0.5, 2.9, 48.0), &quiet));
    // Its own work is no excuse of the machine.
    for after in [&quiet, &busy] {
        assert!(held_up(part(13.3, 14.0, 14.0, 35.0), after));
        assert!(held_up(part(0.3, 87.0, 2.9, 34.7), after));
    }
}

/// The median of the longest of every second since `start`.
fn usual(start: std::time::Instant, spans: &[(std::time::Instant, std::time::Duration)]) -> f64 {
    let mut longest = BTreeMap::<u64, std::time::Duration>::new();
    for (at, took) in spans {
        let second = longest.entry((*at - start).as_secs()).or_default();
        *second = (*second).max(*took);
    }
    let mut longest: Vec<_> = longest.into_values().collect();
    longest.sort();
    longest[longest.len() / 2].as_secs_f64() * 1e3
}

/// The same key for the sockets of `presence_client`.
fn pair_of(keys: &Keys) -> secp256k1::Keypair {
    let secret = keys.secret_key().to_secret_bytes();
    secp256k1::Keypair::from_seckey_slice(secp256k1::SECP256K1, &secret).unwrap()
}

/// T29, on a real server with the server's own rule and a vault of thousands of pages: a question
/// that is shown does not hold up the thread that sends everybody's poses, so nobody can tell by
/// the times of the poses that there is one. Nor does an identifier of nothing, which anybody can
/// show.
///
/// Room, sockets and look share one thread here, as they do in the server. Not covered: a release
/// build, a network, a headset that is worn, and a corpus on GitHub or on a slow disk.
#[actix_web::test]
async fn a_question_does_not_hold_up_the_room() {
    use futures::{SinkExt, StreamExt};
    use presence_client::{enter, Entry, DEMO_ROOM};
    use tokio_tungstenite::tungstenite::Message as Frame;
    use visionclaw_server::handlers::presence_handler::{
        new_seen_nonce_cache, ws_presence, PresenceHandlerState,
    };
    use visionclaw_server::services::node_sight::NoSight;
    use visionclaw_server::services::nostr_identity_verifier::NostrIdentityVerifier;
    use visionclaw_xr_presence::{wire, AvatarId, PoseFrame, Transform};

    let names: Vec<String> = (0..MANY_PAGES).map(|n| format!("Page {n}")).collect();
    let text = public("Page", &"A line of a page that is made up.\n".repeat(20));
    let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), text.as_str())).collect();
    let w = World::new(&files).await;
    let generators: String = (0..200)
        .map(|n| {
            format!(
                "  - did: did:nostr:{n:064x}\n    label: agent {n}\n    kind: agent\n    principal: did:nostr:{}\n",
                hex(&w.admin)
            )
        })
        .collect();
    std::fs::create_dir_all(w.dir.path().join("ontology")).unwrap();
    let roster = w.dir.path().join("ontology/attribution.yaml");
    std::fs::write(roster, format!("generators:\n{generators}")).unwrap();
    let question = link("Page 1", "Page 2");
    let id = id_of(&question);
    w.load(&bundle(
        "g1",
        true,
        vec![found(question, Evidence::default())],
    ))
    .await;

    let settings = PresenceRoomSettings::from_values(None, None, None);
    let rooms = web::Data::new(PresenceHandlerState {
        registry: w.present.clone(),
        identity_verifier: Arc::new(NostrIdentityVerifier::new()),
        seen_nonces: new_seen_nonce_cache(),
        max_members_per_room: settings.max_members_per_room,
        admission: Arc::new(ConfiguredRoomAdmission::new(settings, Some(roles().await))),
        node_sight: Arc::new(NoSight),
        question_sight: Some(w.state.clone().into_inner()),
    });
    // With room for all turns of two runs: to grow it would be work of the room's thread.
    let turns = web::Data::new(Turns::new(Vec::with_capacity(100_000).into()));
    let seen_by_thread = turns.clone();
    let server = actix_web::HttpServer::new(move || {
        App::new()
            .app_data(rooms.clone())
            .app_data(seen_by_thread.clone())
            .route("/watch", web::get().to(watch_this_thread))
            .route("/ws/presence", web::get().to(ws_presence))
    })
    .workers(1)
    .bind("127.0.0.1:0")
    .unwrap();
    let address = server.addrs()[0];
    actix_web::rt::spawn(server.run());
    let watching = reqwest::get(format!("http://{address}/watch")).await;
    assert!(watching.unwrap().status().is_success());

    let url = format!("ws://{address}/ws/presence");
    let headset = async |keys: &Keys| match enter(&url, DEMO_ROOM, &pair_of(keys)).await {
        Entry::Joined(socket, _) => socket.split(),
        refused => panic!("may enter: {refused:?}"),
    };
    // What arrives at a headset: when each pose does, and the texts.
    type Heard = Arc<std::sync::Mutex<(Vec<std::time::Instant>, Vec<String>)>>;
    let listen = |mut from: futures::stream::SplitStream<Box<presence_client::Socket>>| {
        let heard = Heard::default();
        let into = heard.clone();
        actix_web::rt::spawn(async move {
            while let Some(Ok(frame)) = from.next().await {
                match frame {
                    Frame::Binary(_) => into.lock().unwrap().0.push(std::time::Instant::now()),
                    Frame::Text(text) => into.lock().unwrap().1.push(text),
                    _ => {}
                }
            }
        });
        heard
    };
    let (mut shower, from) = headset(&w.editor).await;
    listen(from);
    let (mut told, from) = headset(&w.admin).await;
    let told_heard = listen(from);
    let says = |candidate: Option<&str>| {
        let state = json!({ "type": "participant_state", "candidate": candidate });
        Frame::Text(state.to_string())
    };
    told.send(says(None)).await.unwrap();
    let (mut viewer, from) = headset(&someone(UserRole::Viewer).await).await;
    let outsider = listen(from);
    viewer.send(says(None)).await.unwrap();
    let mover = someone(UserRole::Viewer).await;
    let (mut poses, from) = headset(&mover).await;
    listen(from);
    let room = RoomId::parse(DEMO_ROOM).unwrap();
    actix_web::rt::spawn(async move {
        let who = AvatarId::from_did(&did(&mover));
        let every = std::time::Duration::from_micros(1_000_000 / POSES_A_SECOND);
        let mut clock = actix_web::rt::time::interval(every);
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        for n in 1.. {
            clock.tick().await;
            let pose = PoseFrame {
                timestamp_us: n * 1_000_000 / POSES_A_SECOND,
                head: Transform {
                    position: [0.5, 1.6, -0.3],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                },
                left_hand: None,
                right_hand: None,
            };
            let bytes = wire::encode(&pose, &room, &who).unwrap();
            if poses.send(Frame::Binary(bytes.to_vec())).await.is_err() {
                return;
            }
        }
    });

    let measure = async || {
        // What was said just before has been heard, and is part of it.
        let start = std::time::Instant::now();
        actix_web::rt::time::sleep(MEASURED).await;
        let turns: Vec<Turn> = turns.lock().unwrap().clone();
        let turns: Vec<Turn> = turns.into_iter().filter(|turn| turn.at >= start).collect();
        let arrived = outsider.lock().unwrap().0.clone();
        let waits: Vec<_> = arrived
            .windows(2)
            .filter(|pair| pair[0] >= start)
            .map(|pair| (pair[1], pair[1] - pair[0]))
            .collect();
        assert!(waits.len() > 100, "poses arrive: {}", waits.len());
        let ms = |of: fn(&Turn) -> std::time::Duration| {
            turns.iter().map(of).max().unwrap().as_secs_f64() * 1e3
        };
        let pauses: Vec<_> = turns.iter().map(|turn| (turn.at, turn.took)).collect();
        let work: Vec<_> = turns.iter().map(|turn| (turn.at, turn.worked)).collect();
        Pauses {
            most_work: ms(|turn| turn.worked),
            usual_work: usual(start, &work),
            longest: ms(|turn| turn.took),
            usual: usual(start, &pauses),
            usual_at_socket: usual(start, &waits),
        }
    };
    let told_of_it = |heard: &Heard| heard.lock().unwrap().1.iter().any(|t| t.contains(&id));
    let nothing = id_of(&link("Page 3", "Page 4"));
    actix_web::rt::time::sleep(ROUND).await;
    let outsiders_texts = outsider.lock().unwrap().1.clone();
    let mut verdict = Verdict::TooBusy;
    // Once more if the machine was too busy, and not if the room was held up.
    for _ in 0..2 {
        let before = measure().await;
        // The very first look also lists the corpus.
        shower.send(says(Some(&id))).await.unwrap();
        let with = measure().await;
        assert!(told_of_it(&told_heard), "an Editor is told of it");
        shower.send(says(None)).await.unwrap();
        actix_web::rt::time::sleep(ROUND).await;
        viewer.send(says(Some(&nothing))).await.unwrap();
        let of_nothing = measure().await;
        viewer.send(says(None)).await.unwrap();
        actix_web::rt::time::sleep(ROUND).await;
        let after = measure().await;
        println!("no question, before: {before:?}");
        println!("a question:          {with:?}");
        println!("a Viewer's nothing:  {of_nothing:?}");
        println!("no question, after:  {after:?}");
        let parts = [("a question", with), ("a Viewer's nothing", of_nothing)];
        verdict = judge(&before, &parts, &after);
        if verdict != Verdict::TooBusy {
            break;
        }
    }

    assert_eq!(
        outsider.lock().unwrap().1,
        outsiders_texts,
        "the same bytes"
    );
    match verdict {
        Verdict::NotHeldUp => {}
        Verdict::HeldUp(how) => panic!("{how}; the numbers are above"),
        Verdict::TooBusy => panic!(
            "this machine was too busy to measure pauses, twice: they were long without a question \
             too. If only the first 'before' above is short, the room may stay held up after a question \
             is taken back; otherwise run it again on a quieter machine"
        ),
    }
}

/// Set for the process that [`the_log_does_not_tell_that_a_question_is_shown`] starts.
const OWN_LOG: &str = "CO_ANALYSIS_TEST_OWN_LOG";

/// What the graph of a test says by itself some time after it was loaded, whoever is in a room.
const OF_THE_GRAPH: [&str; 2] = ["Auto-community: GPU manager", "no engine frame after"];

/// Every line of a log, without its time.
#[derive(Clone, Default)]
struct Lines(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What the server logs when the corpus of the questions cannot be listed.
const NOT_LISTED: &str = "Co-analysis: the corpus could not be listed";

impl Lines {
    fn text(&self) -> String {
        let text = std::mem::take(&mut *self.0.lock().unwrap());
        String::from_utf8(text).unwrap()
    }

    fn take(&self) -> BTreeSet<String> {
        let text = self.text();
        let by_itself = |line: &&str| OF_THE_GRAPH.iter().any(|said| line.contains(said));
        let lines = text.lines().filter(|line| !by_itself(line));
        lines.map(str::to_string).collect()
    }
}

/// The source for a corpus on GitHub, whose requests all end at a stand-in for the way there, which
/// counts them and answers none. For a process of its own: every client goes that way from then on.
async fn github_out_of_reach() -> (GitHubSource, Arc<AtomicUsize>) {
    let way = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    for unset in ["NO_PROXY", "no_proxy", "https_proxy"] {
        std::env::remove_var(unset);
    }
    let address = way.local_addr().unwrap();
    std::env::set_var("HTTPS_PROXY", format!("http://{address}"));
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    actix_web::rt::spawn(async move {
        while way.accept().await.is_ok() {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    let config = GitHubConfig {
        base_paths: vec!["knowledge".into(), "working".into()],
        ..GitHubConfig::disabled()
    };
    let settings = visionclaw_server::config::AppFullSettings::default();
    let settings = Arc::new(tokio::sync::RwLock::new(settings));
    let client = GitHubClient::new(config, settings).await.unwrap();
    let api = EnhancedContentAPI::new(Arc::new(client));
    (GitHubSource::new(Arc::new(api)), asked)
}

/// T29: whoever reads the log does not learn from it that a question is shown. In a process of its
/// own, because a log is of the whole process, and other tests write to it too.
#[actix_web::test]
async fn the_log_does_not_tell_that_a_question_is_shown() {
    if std::env::var_os(OWN_LOG).is_none() {
        let name = "the_log_does_not_tell_that_a_question_is_shown";
        let own = tokio::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env(OWN_LOG, "1")
            .output();
        let own = own.await.unwrap();
        let said = |of: &[u8]| String::from_utf8_lossy(of).into_owned();
        assert!(
            own.status.success(),
            "{}{}",
            said(&own.stdout),
            said(&own.stderr)
        );
        assert!(
            said(&own.stdout).contains("1 passed"),
            "{}",
            said(&own.stdout)
        );
        return;
    }
    let lines = Lines::default();
    let into = lines.clone();
    // As the server sets it up, with the lines of `log`, and more of this server's own.
    tracing_subscriber::fmt()
        .with_env_filter("info,visionclaw_server=debug")
        .without_time()
        .with_ansi(false)
        .with_writer(move || into.clone())
        .init();
    let w = world().await;
    let (github, asked_of_github) = github_out_of_reach().await;
    assert!(w.vault.github.set(github).is_ok());
    let (id, candidate) = kettle();
    w.load(&bundle("g1", true, vec![candidate.clone()])).await;
    let shower = w.enter(OPEN_ROOM, &w.editor).await;
    let told = w.enter(OPEN_ROOM, &w.admin).await;
    let viewer = w.enter(OPEN_ROOM, &someone(UserRole::Viewer).await).await;
    // Three looks, and the listing before the first.
    let looks = std::time::Duration::from_secs(3);
    let listen = async || {
        actix_web::rt::time::sleep(looks).await;
        lines.take()
    };
    listen().await;
    let without = listen().await;
    shower.shows(Some(&id)).await;
    let with = listen().await;
    assert!(told.told().iter().any(|text| text.contains(&id)));
    shower.shows(None).await;
    viewer.shows(Some(&id_of(&link("Tray", "Spoon")))).await;
    let of_nothing = listen().await;
    assert_eq!(with, without);
    assert_eq!(of_nothing, without);
    let asked = asked_of_github.load(Ordering::SeqCst);
    assert!(asked >= 2, "each page was asked of GitHub: {asked}");
    // The same listing by anybody else is logged, so it would have been heard.
    let source = LocalDirectorySource::new(w.dir.path(), vec!["knowledge".into()]);
    source.list_pages().await.unwrap();
    let control = lines.take();
    assert!(
        control.iter().any(|line| line.contains("Vault source")),
        "{control:?}"
    );
    // So is the same page fetched by anybody else, such as the sync.
    let github = w.vault.github.get().unwrap();
    let page = github.page_at("knowledge/Kettle.md").unwrap();
    assert!(github.fetch_page(&page).await.is_err());
    let control = lines.take();
    assert!(
        control.iter().any(|line| line.contains("Kettle.md")),
        "{control:?}"
    );

    // A corpus that cannot be listed is logged once, in the same words whether somebody reads a
    // question or shows one.
    let mut said = Vec::new();
    for shows in [false, true] {
        let w = world().await;
        w.load(&bundle("g1", true, vec![candidate.clone()])).await;
        w.vault.away.store(true, Ordering::SeqCst);
        lines.text();
        for _ in 0..3 {
            if shows {
                assert_eq!(w.told_of(&id, &[&w.editor]).await, [false]);
            } else {
                let reply = w.get(&format!("/api/candidates/{id}"), &w.editor).await;
                reply.is(503, "unavailable");
            }
        }
        let text = lines.text();
        let of_it = text.lines().filter(|line| line.contains(NOT_LISTED));
        said.push(of_it.map(str::to_string).collect::<Vec<_>>());
    }
    assert_eq!(said[0].len(), 1, "{said:?}");
    assert!(said[0][0].contains("WARN"), "{said:?}");
    assert_eq!(said[0], said[1]);
}
