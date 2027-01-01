//! `/api/candidates`: questions about what the graph may be missing, for Editors, and blind until
//! one's own verdict (ADR-2281).
//!
//! The routes are mounted only while the experiment is on ([`crate::config::co_analysis`]). Whoever
//! may not use them (`candidate_caller`) gets the answer of a path that does not exist: from here
//! its 404, which the general gate turns into the 403 of any write by a key below that level
//! ([`crate::middleware::RbacGate::serving_candidates`]).
//!
//! | Route | Answer |
//! |---|---|
//! | `GET /candidates?after=&limit=` | [`CandidateList`], sorted by identifier |
//! | `GET /candidates/{id}` | [`CandidateReply`] |
//! | `POST /candidates/{id}/verdicts` | takes a [`VerdictRequest`], answers [`CandidateReply`] or a [`VerdictConflict`] |
//! | `GET /candidates/{id}/proposal` | [`ProposalDraft`] |
//! | `DELETE /candidates/verdicts/mine` | 204; also for one who has no role any more |
//! | `POST /candidates/verdicts/erase` | takes `{"person": <key>}`, answers 204, administrators only |
//! | `POST /candidates/runs` | takes a bundle, answers 204, administrators only |
//!
//! **What is left out leaves no sign.** Every read asks [`CandidateSight::now`] and then the
//! corpus itself, and shows a candidate only if every page it names is public in both. One that is
//! hidden, erased or was never there gives the same 404, and the list neither counts it nor leaves
//! a gap.
//!
//! Until the first sync since the start has finished its erasure, every route answers 503: the store
//! may be an old copy that was put back. Only one's own verdicts can be erased before.
//!
//! **The list is sorted by identifier**, a digest of the question alone. Neither score, method,
//! time of loading nor verdict goes into it, so the order tells nothing about them.
//!
//! **In a shared room** (ADR-2282, point 7) a person may show that a question is open. The room asks
//! [`CoAnalysis`] who may be told ([`QuestionSight`]): those whom `GET /candidates/{id}` would answer.
//! A verdict that names a room is taken only from somebody who is in it.
//!
//! Nothing here writes to the graph, announces anything or logs anything, and no other log keeps an
//! address of these routes ([`crate::utils::log_path`]). A person's key is never in one.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use actix::Addr;
use actix_web::body::{BoxBody, MessageBody};
use actix_web::dev::{ServiceRequest, ServiceResponse};
use actix_web::http::{header, StatusCode};
use actix_web::middleware::{from_fn, Next};
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse, ResponseError, Route};
use bytes::BytesMut;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use visionclaw_candidate::{
    Bundle, BundleError, CandidateBlind, CandidateId, CandidateList, CandidateListItem,
    CandidateReply, CandidateRevealed, PageName, PageTitle, ProposalDraft, PublicKey, Refusal,
    RefusalCode, Unreadable, Verdict, VerdictConflict, VerdictRequest,
};
use visionclaw_domain::utils::visibility_filter::HiddenLinks;
use visionclaw_xr_presence::ports::RoomAdmission;
use visionclaw_xr_presence::{Did, RoomError, RoomId};

use super::candidate_caller::{is_a_person, nip98_header, signer, CallerCheck, NoCaller};
use super::presence_handler::PresenceRoomRegistry;
use crate::actors::graph_service_supervisor::GraphServiceSupervisor;
use crate::actors::presence_actor::WhoIsHere;
use crate::adapters::sqlite_candidate_repository::{
    BlindRecord, CandidateStoreError, NewVerdict, RevealedRecord, SqliteCandidateRepository,
    VerdictOutcome,
};
use crate::adapters::SqliteSettingsRepository;
use crate::app_state::AppState;
use crate::middleware::rate_limit::RateLimitConfig;
use crate::middleware::rbac_gate::LetIn;
use crate::middleware::signed_body::{body_matches, MAX_SIGNED_BODY};
use crate::middleware::{AuthenticatedUser, RateLimit};
use crate::models::rbac::UserRole;
use crate::services::candidate_passages::{CorpusUnreadable, PresentCorpus, PresentPage};
use crate::services::candidate_sight::{CandidateSight, SightError};
use crate::services::corpus_source::CorpusSource;
use crate::services::headset_signer::HeadsetSigner;
use crate::services::question_sight::{QuestionAccess, QuestionLook, QuestionSight};
use crate::services::role_store::RoleStore;
use crate::services::room_admission::{ConfiguredRoomAdmission, PresenceRoomSettings};
use crate::utils::nip98::claimed_payload_hash;

/// Entries of a page of the list if the caller does not say: about what a panel shows at once.
const LIST_DEFAULT: usize = 20;
/// The most entries of a page. Every page that an entry names is read from the corpus, so a longer
/// one would keep the caller waiting.
const LIST_MAX: usize = 50;
/// The most requests of one person in [`LIMIT_WINDOW`], from all their devices together: two a
/// second, more than somebody who reads the questions can make. Each one reads files of the corpus.
const LIMIT_REQUESTS: usize = 120;
/// The time over which [`LIMIT_REQUESTS`] are counted.
const LIMIT_WINDOW: Duration = Duration::from_secs(60);
/// The most bytes of a verdict's body, or of a request to erase a person's: several times a
/// verdict, a digest and a room.
const SMALL_BODY: usize = 4096;

/// What the routes work with.
pub struct CoAnalysisParts {
    /// The open store.
    pub store: Arc<SqliteCandidateRepository>,
    /// The graph the server holds, which says what is public.
    pub graph: Addr<GraphServiceSupervisor>,
    /// Where the record of unpublished pages is.
    pub record: Arc<SqliteSettingsRepository>,
    /// The corpus the sync reads.
    pub corpus: Arc<dyn CorpusSource>,
    /// The stored roles. Without them every answer is 503.
    pub roles: Option<Arc<RoleStore>>,
    /// The paired headsets. `None` means that the pairings could not be opened, not that there
    /// are none: every answer is 503.
    pub headsets: Option<Arc<HeadsetSigner>>,
    /// Who is on the list of a private room.
    pub rooms: ConfiguredRoomAdmission,
    /// The rooms that somebody is in now.
    pub present: PresenceRoomRegistry,
    /// This server's own signing key, which is no person's.
    pub server_key: Option<String>,
    /// Whether a bundle of the real corpus may be loaded: the owner's trial (ADR-2275).
    pub takes_real_bundles: bool,
}

/// The state of the routes, one for all workers.
pub struct CoAnalysis {
    store: Arc<SqliteCandidateRepository>,
    graph: Addr<GraphServiceSupervisor>,
    record: Arc<SqliteSettingsRepository>,
    corpus: PresentCorpus,
    rooms: ConfiguredRoomAdmission,
    present: PresenceRoomRegistry,
    check: CallerCheck,
    limit: RateLimit,
    takes_real_bundles: bool,
}

/// Whom a route lets in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum For {
    /// People with a stored role of Editor or above, on any of their devices.
    Editors,
    /// Administrators, with their own key.
    Admins,
    /// Whoever has given verdicts, with the key they were given under, and Editors with their own.
    Authors,
}

impl CoAnalysis {
    /// The state for a server's `app`, or `None` if the experiment is off or its store could not
    /// be opened: then no route is mounted. A store alone does not mean that it is on.
    #[must_use]
    pub fn if_on(
        app: &AppState,
        corpus: Arc<dyn CorpusSource>,
        roles: Option<Arc<RoleStore>>,
        rooms: PresenceRoomSettings,
        present: PresenceRoomRegistry,
    ) -> Option<Self> {
        let store = app.candidate_repository.clone();
        let store = store.filter(|_| app.co_analysis.is_on())?;
        Some(Self::new(CoAnalysisParts {
            store,
            graph: app.graph_service_addr.clone(),
            record: app.sqlite_settings_repository.clone(),
            corpus,
            rooms: ConfiguredRoomAdmission::new(rooms, roles.clone()),
            present,
            roles,
            headsets: app.headset_signer.clone(),
            server_key: app.acsp_client.as_ref().map(|c| c.pubkey_hex()),
            takes_real_bundles: app.co_analysis.takes_real_bundles(),
        }))
    }

    /// Put the state together.
    #[must_use]
    pub fn new(parts: CoAnalysisParts) -> Self {
        Self {
            store: parts.store,
            graph: parts.graph,
            record: parts.record,
            corpus: PresentCorpus::new(parts.corpus.clone()),
            rooms: parts.rooms,
            present: parts.present,
            check: CallerCheck {
                roles: parts.roles,
                headsets: parts.headsets,
                corpus: parts.corpus,
                server_key: parts.server_key,
            },
            limit: RateLimit::new(
                RateLimitConfig::new(LIMIT_REQUESTS, LIMIT_WINDOW).with_user_id(),
            ),
            takes_real_bundles: parts.takes_real_bundles,
        }
    }

    /// Whether a bundle of the real corpus may be loaded.
    #[must_use]
    pub fn takes_real_bundles(&self) -> bool {
        self.takes_real_bundles
    }

    /// The person behind `req`, if the route is for them and this server can answer yet.
    ///
    /// Before the first sync since the start it cannot. The store may be an old copy that was put
    /// back, and so may be the graph and the record of unpublished pages: only the sync finds out
    /// which page has turned private since, and erases what is due (ADR-2280, points 9 and 11).
    ///
    /// Erasing one's own verdicts waits for none of that and asks for no role: whoever proves the key
    /// that a verdict was given under may take it back. Verdicts are stored under the person's own
    /// key, so the key of a headset never proves that.
    async fn admit(&self, req: &HttpRequest, route: For) -> Result<PublicKey, Refused> {
        let signer = signer(req).await?;
        if route == For::Authors && self.store.has_judged(&signer).await? {
            return Ok(signer);
        }
        let caller = self.check.caller(signer).await?;
        if !self.store.is_checked() {
            return Err(Refused::Because(RefusalCode::Unavailable));
        }
        if route == For::Admins && !caller.role.satisfies(UserRole::Admin) {
            return Err(Refused::Because(RefusalCode::AdminOnly));
        }
        if route != For::Editors && caller.by_headset {
            return Err(Refused::Because(RefusalCode::OwnKeyOnly));
        }
        Ok(caller.person)
    }

    async fn sight(&self) -> Result<CandidateSight, Refused> {
        Ok(CandidateSight::now(&self.graph, &self.record).await?)
    }

    /// The candidate as `person` may see it now. Not there, erased and hidden are one answer.
    async fn seen(
        &self,
        id: &CandidateId,
        person: &PublicKey,
        sight: &CandidateSight,
    ) -> Result<Seen, Refused> {
        let record = match self.store.revealed(id, person).await? {
            Some(revealed) => Record::Revealed(revealed),
            None => {
                let blind = self.store.blind(id, person).await?;
                Record::Blind(blind.ok_or(Refused::NotFound)?)
            }
        };
        let blind = record.blind();
        let pages = self.shown_pages(blind, sight).await?;
        let pages = pages.ok_or(Refused::NotFound)?;
        let hidden = sight.hidden_links().await?;
        Ok(Seen {
            record,
            pages,
            hidden,
        })
    }

    /// The pages that `record` names, or `None` if it may not be shown. That is the same for
    /// everybody who may use the routes.
    async fn shown_pages(
        &self,
        record: &BlindRecord,
        sight: &CandidateSight,
    ) -> Result<Option<HashMap<PageName, PresentPage>>, Refused> {
        if !sight.may_show(&record.question, &record.evidence) {
            return Ok(None);
        }
        let named = named_pages(record);
        let pages = self.corpus.public_pages(&named).await?;
        Ok(all_of(&named, &pages).then_some(pages))
    }

    /// Whether `person` is in the room `id` now, at a desk or in a headset, and it admits them.
    ///
    /// A headset enters a room with its own key, which stands for the human it is paired with here
    /// as everywhere (ADR-2281, point 2). So for a private room it is enough that the key which
    /// they are in the room with is on its list.
    async fn check_room(&self, id: &str, person: &PublicKey) -> Result<(), Refused> {
        let unknown = || Refused::Because(RefusalCode::Unavailable);
        let room = RoomId::parse(id).map_err(|_| Refused::Because(RefusalCode::NotUnderstood))?;
        // Taken out of the map first: its lock is not held while the room is asked.
        let actor = self.present.get(room.as_str()).map(|actor| actor.clone());
        let here = match actor {
            // A room that has just emptied has stopped, and nobody is in it.
            Some(actor) => actor.send(WhoIsHere).await.unwrap_or_default(),
            None => Vec::new(),
        };
        for did in here {
            let did = Did::parse(did).map_err(|_| unknown())?;
            let Ok(key) = PublicKey::new(did.pubkey_hex().to_ascii_lowercase()) else {
                continue;
            };
            if self.check.person_of(&key).await? != *person {
                continue;
            }
            match self.rooms.admit(&room, &did).await {
                Ok(()) => return Ok(()),
                Err(RoomError::NotAdmitted { .. }) => {}
                Err(_) => return Err(unknown()),
            }
        }
        Err(Refused::Because(RefusalCode::NotInRoom))
    }

    /// Who of `asked` may be told of which question now: whoever `GET /candidates/{id}` would answer.
    ///
    /// Only a question that is there for somebody without a verdict on it. One that no run finds
    /// any more is there only for those who have judged it, so to pass that on would tell of a
    /// verdict.
    ///
    /// The room waits for none of this, but polls it on its own thread. So first come the refusals
    /// that cost a lookup by key: nothing that a person without the role shows, or that is no
    /// question here, makes the server read its corpus. What reads files or goes through the graph
    /// runs on the blocking pool.
    async fn who_may_see(&self, asked: &QuestionLook) -> Result<QuestionAccess, Refused> {
        let mut access = QuestionAccess::default();
        if !self.store.is_checked() {
            return Ok(access);
        }
        let mut found = BTreeMap::new();
        for (holder, question) in &asked.shown {
            if found.contains_key(question) || self.editor(holder).await?.is_none() {
                continue;
            }
            let Ok(id) = question.parse::<CandidateId>() else {
                continue;
            };
            if let Some(record) = self.store.found_now(&id).await? {
                found.insert(question, record);
            }
        }
        if found.is_empty() {
            return Ok(access);
        }
        let named: BTreeSet<PageName> = found.values().flat_map(named_pages).collect();
        // This may take long: a listing, and every file. So what the graph says, who is an Editor
        // and whether the question is still there are asked after it, in this order.
        let pages = self.corpus.public_pages_as_listed(&named).await?;
        let sight = CandidateSight::of_pages_now(&self.graph, &self.record, named).await?;
        let roster = self.check.roster().await?;
        let mut keys = Vec::new();
        for key in &asked.keys {
            let person = self.editor(key).await?;
            if person.is_some_and(|person| is_a_person(&person, roster.as_ref())) {
                keys.push(key);
            }
        }
        for (question, record) in found {
            let may_show = sight.may_show(&record.question, &record.evidence)
                && all_of(&named_pages(&record), &pages);
            // With other evidence it names other pages, which the next look asks about.
            if may_show && self.store.found_now(&record.id).await?.as_ref() == Some(&record) {
                keys.iter().for_each(|key| access.allow(key, question));
            }
        }
        Ok(access)
    }

    /// The person behind `key`, if they have the role that the routes ask for. The roster is not
    /// asked here.
    async fn editor(&self, key: &str) -> Result<Option<PublicKey>, Refused> {
        let Ok(signer) = PublicKey::new(key) else {
            return Ok(None);
        };
        match self.check.by_role(signer).await {
            Ok(caller) => Ok(Some(caller.person)),
            Err(NoCaller::NotFound) => Ok(None),
            Err(NoCaller::Unreadable) => Err(NoCaller::Unreadable.into()),
        }
    }
}

/// Every page that `record` names, in its question or its evidence.
fn named_pages(record: &BlindRecord) -> BTreeSet<PageName> {
    record.evidence.named_pages(&record.question)
}

fn all_of(named: &BTreeSet<PageName>, pages: &HashMap<PageName, PresentPage>) -> bool {
    named.iter().all(|page| pages.contains_key(page))
}

/// A question goes round a room only among those whom the routes would answer about it.
impl QuestionSight for CoAnalysis {
    fn look(
        self: Arc<Self>,
        asked: QuestionLook,
    ) -> Pin<Box<dyn Future<Output = QuestionAccess> + Send>> {
        Box::pin(async move { self.who_may_see(&asked).await.unwrap_or_default() })
    }
}

/// What the store has for a person.
enum Record {
    Blind(BlindRecord),
    Revealed(RevealedRecord),
}

impl Record {
    fn blind(&self) -> &BlindRecord {
        match self {
            Self::Blind(blind) => blind,
            Self::Revealed(revealed) => &revealed.blind,
        }
    }
}

/// A candidate that passed the page check, with the pages it names.
struct Seen {
    record: Record,
    pages: HashMap<PageName, PresentPage>,
    hidden: Option<HiddenLinks>,
}

impl Seen {
    fn reply(self) -> CandidateReply {
        match self.record {
            Record::Blind(record) => {
                CandidateReply::Blind(blind_reply(record, &self.pages, self.hidden.as_ref()))
            }
            Record::Revealed(record) => CandidateReply::Revealed(CandidateRevealed {
                candidate: blind_reply(record.blind, &self.pages, self.hidden.as_ref()),
                findings: record.findings,
                verdicts: record.verdicts,
                verdict_removed: record.verdict_removed,
            }),
        }
    }

    /// The blind form, also for someone who has judged.
    fn into_blind(self) -> CandidateBlind {
        let record = match self.record {
            Record::Blind(blind) => blind,
            Record::Revealed(revealed) => revealed.blind,
        };
        blind_reply(record, &self.pages, self.hidden.as_ref())
    }
}

/// The blind view. It is given no finding and nobody else's verdict, and its result has no field
/// for them.
fn blind_reply(
    record: BlindRecord,
    pages: &HashMap<PageName, PresentPage>,
    hidden: Option<&HiddenLinks>,
) -> CandidateBlind {
    CandidateBlind::new(
        record.id,
        record.basis,
        record.synthetic,
        record.question,
        record.evidence,
        |page| title(pages, page),
        |page, excerpt| pages.get(page)?.passage(excerpt, hidden),
    )
}

fn title(pages: &HashMap<PageName, PresentPage>, page: &PageName) -> String {
    let title = pages.get(page).map(|p| p.title.clone());
    title.unwrap_or_else(|| page.to_string())
}

/// Why a request is refused. None of them names a page or a candidate, or quotes the request.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
enum Refused {
    /// The reply of a route that does not exist: no body.
    #[error("not found")]
    NotFound,
    #[error("refused: {0}")]
    Because(RefusalCode),
    /// With the place of the fault, and nothing of what stands there.
    #[error("refused: {0}")]
    Unreadable(Unreadable),
}

impl ResponseError for Refused {
    fn status_code(&self) -> StatusCode {
        match self {
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Unreadable(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Because(code) => match code {
                RefusalCode::BodyNotSigned => StatusCode::UNAUTHORIZED,
                RefusalCode::AdminOnly | RefusalCode::OwnKeyOnly | RefusalCode::NotInRoom => {
                    StatusCode::FORBIDDEN
                }
                RefusalCode::NotWorthPursuing => StatusCode::CONFLICT,
                RefusalCode::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
                RefusalCode::NotUnderstood
                | RefusalCode::BundleUnreadable
                | RefusalCode::BundleSchema
                | RefusalCode::BundleDigest
                | RefusalCode::BundleInvalid
                | RefusalCode::BundleSharedIdentifier
                | RefusalCode::BundleNotSynthetic => StatusCode::UNPROCESSABLE_ENTITY,
                RefusalCode::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
            },
        }
    }

    fn error_response(&self) -> HttpResponse {
        let status = self.status_code();
        let (error, at) = match *self {
            Self::NotFound => return HttpResponse::build(status).finish(),
            Self::Because(error) => (error, None),
            Self::Unreadable(at) => (RefusalCode::BundleUnreadable, Some(at)),
        };
        sent(status, &Refusal { error, at })
    }
}

impl From<NoCaller> for Refused {
    fn from(why: NoCaller) -> Self {
        match why {
            NoCaller::NotFound => Self::NotFound,
            NoCaller::Unreadable => Self::Because(RefusalCode::Unavailable),
        }
    }
}

impl From<SightError> for Refused {
    fn from(_: SightError) -> Self {
        Self::Because(RefusalCode::Unavailable)
    }
}

impl From<CorpusUnreadable> for Refused {
    fn from(_: CorpusUnreadable) -> Self {
        Self::Because(RefusalCode::Unavailable)
    }
}

impl From<CandidateStoreError> for Refused {
    fn from(why: CandidateStoreError) -> Self {
        Self::Because(match why {
            CandidateStoreError::SharedIdentifier => RefusalCode::BundleSharedIdentifier,
            _ => RefusalCode::Unavailable,
        })
    }
}

impl From<BundleError> for Refused {
    fn from(why: BundleError) -> Self {
        Self::Because(match why {
            BundleError::Json(at) => return Self::Unreadable(at),
            BundleError::UnknownSchema(_) => RefusalCode::BundleSchema,
            BundleError::WrongDigest => RefusalCode::BundleDigest,
            BundleError::SharedIdentifier(_) => RefusalCode::BundleSharedIdentifier,
            _ => RefusalCode::BundleInvalid,
        })
    }
}

type Answer = Result<HttpResponse, Refused>;
type State = web::Data<CoAnalysis>;
/// The person that [`let_in`] has found, for the handler.
type ByPerson = web::ReqData<PublicKey>;

/// Mount the routes on the `/api` scope.
pub(crate) fn configure(cfg: &mut web::ServiceConfig, state: State) {
    let limit = state.limit.clone();
    // The last one wrapped runs first. So nobody is counted who is not let in, and nobody can tell
    // these routes by a 429 that an unknown path does not give.
    let open_to = |who: For, route: Route| {
        route
            .wrap(limit.clone())
            .wrap(from_fn(move |req, next| let_in(who, req, next)))
    };
    // Another method on one of the paths is an unknown route too, and not a 405.
    let resource = |path: &str| web::resource(path).default_service(web::to(not_found));
    cfg.service(
        web::scope("/candidates")
            .app_data(state)
            .service(resource("").route(open_to(For::Editors, web::get().to(list))))
            .service(resource("/runs").route(open_to(For::Admins, web::post().to(load))))
            .service(
                resource("/verdicts/mine")
                    .route(open_to(For::Authors, web::delete().to(erase_mine))),
            )
            .service(
                resource("/verdicts/erase")
                    .route(open_to(For::Admins, web::post().to(erase_person))),
            )
            .service(resource("/{id}").route(open_to(For::Editors, web::get().to(read))))
            .service(resource("/{id}/verdicts").route(open_to(For::Editors, web::post().to(judge))))
            .service(resource("/{id}/proposal").route(open_to(For::Editors, web::get().to(draft)))),
    );
}

async fn not_found() -> HttpResponse {
    HttpResponse::NotFound().finish()
}

/// Let the request through if the route is for whoever signed it, and hand on which person that is.
/// Every answer but the one of an unknown path is marked for the general gate.
async fn let_in(
    who: For,
    req: ServiceRequest,
    next: Next<impl MessageBody + 'static>,
) -> Result<ServiceResponse<BoxBody>, actix_web::Error> {
    let state = req.app_data::<State>().cloned();
    let state = state.ok_or(Refused::Because(RefusalCode::Unavailable))?;
    let mut answer = match state.admit(req.request(), who).await {
        Ok(person) => {
            // The rate limit counts by this one: the person, whichever of their keys signed.
            let pubkey = person.to_string();
            req.extensions_mut().insert(AuthenticatedUser { pubkey });
            req.extensions_mut().insert(person);
            next.call(req).await?.map_into_boxed_body()
        }
        Err(Refused::NotFound) => return Ok(req.into_response(Refused::NotFound.error_response())),
        Err(refused) => req.into_response(refused.error_response()),
    };
    answer.response_mut().extensions_mut().insert(LetIn);
    Ok(answer)
}

/// What a person sees depends on them and on this moment, so nobody keeps it.
fn sent(status: StatusCode, body: &impl Serialize) -> HttpResponse {
    HttpResponse::build(status)
        .insert_header((header::CACHE_CONTROL, "no-store"))
        .json(body)
}

/// One of the path's parts, checked. An identifier that has not its form is one that is not there.
fn from_path<T: std::str::FromStr>(req: &HttpRequest, name: &str) -> Option<T> {
    req.match_info().query(name).parse().ok()
}

/// The body, if the signature covers it. The rest of the server takes a signature without a hash
/// of the body; here it is required (ADR-2281, point 4).
async fn signed_body(
    req: &HttpRequest,
    mut payload: web::Payload,
    most: usize,
) -> Result<String, Refused> {
    let not_signed = Refused::Because(RefusalCode::BodyNotSigned);
    let signature = nip98_header(req).filter(|header| claimed_payload_hash(header).is_some());
    let signature = signature.ok_or(not_signed.clone())?;
    let mut body = BytesMut::new();
    while let Some(chunk) = payload.next().await {
        let chunk = chunk.map_err(|_| Refused::Because(RefusalCode::NotUnderstood))?;
        if body.len() + chunk.len() > most {
            return Err(Refused::Because(RefusalCode::TooLarge));
        }
        body.extend_from_slice(&chunk);
    }
    if !body_matches(signature, &body) {
        return Err(not_signed);
    }
    String::from_utf8(body.to_vec()).map_err(|_| Refused::Because(RefusalCode::NotUnderstood))
}

#[derive(Deserialize)]
struct ListQuery {
    after: Option<CandidateId>,
    limit: Option<usize>,
}

async fn list(req: HttpRequest, state: State, person: ByPerson) -> Answer {
    let not_understood = Refused::Because(RefusalCode::NotUnderstood);
    let query = web::Query::<ListQuery>::from_query(req.query_string());
    let ListQuery { mut after, limit } = query.map_err(|_| not_understood.clone())?.into_inner();
    let limit = match limit.unwrap_or(LIST_DEFAULT) {
        0 => return Err(not_understood),
        some => some.min(LIST_MAX),
    };
    let sight = state.sight().await?;
    // One more than asked for tells whether there is more, without a count.
    let wanted = limit + 1;
    let mut items: Vec<CandidateListItem> = Vec::with_capacity(wanted);
    let mut at_the_end = false;
    while items.len() < wanted && !at_the_end {
        let rows = LIST_MAX as u32;
        let batch = state
            .store
            .blind_after(after.as_ref(), rows, &person)
            .await?;
        at_the_end = batch.len() < LIST_MAX;
        after = batch.last().map(|record| record.id.clone());
        let mut public = batch
            .into_iter()
            .filter(|record| sight.may_show(&record.question, &record.evidence));
        // The corpus is read only for as many as are still wanted.
        loop {
            let next: Vec<BlindRecord> = public.by_ref().take(wanted - items.len()).collect();
            if next.is_empty() {
                break;
            }
            let named = |record: &BlindRecord| record.evidence.named_pages(&record.question);
            let all: BTreeSet<PageName> = next.iter().flat_map(named).collect();
            let pages = state.corpus.public_pages(&all).await?;
            let shown = next
                .into_iter()
                .filter(|record| named(record).iter().all(|page| pages.contains_key(page)));
            items.extend(shown.map(|record| list_item(record, &pages)));
        }
    }
    let more = items.len() > limit;
    items.truncate(limit);
    Ok(sent(StatusCode::OK, &CandidateList { items, more }))
}

fn list_item(record: BlindRecord, pages: &HashMap<PageName, PresentPage>) -> CandidateListItem {
    let named: BTreeSet<&PageName> = record.question.named_pages().collect();
    let pages = named.into_iter().map(|page| PageTitle {
        page: page.clone(),
        title: title(pages, page),
    });
    CandidateListItem {
        id: record.id,
        synthetic: record.synthetic,
        wording: record.question.code(),
        pages: pages.collect(),
        question: record.question,
    }
}

async fn read(req: HttpRequest, state: State, person: ByPerson) -> Answer {
    let sight = state.sight().await?;
    let id = from_path(&req, "id").ok_or(Refused::NotFound)?;
    let seen = state.seen(&id, &person, &sight).await?;
    Ok(sent(StatusCode::OK, &seen.reply()))
}

async fn judge(req: HttpRequest, state: State, person: ByPerson, payload: web::Payload) -> Answer {
    let body = signed_body(&req, payload, SMALL_BODY).await?;
    let sight = state.sight().await?;
    // Before the body is looked at, so that an answer about it does not tell of a hidden one.
    let id = from_path(&req, "id").ok_or(Refused::NotFound)?;
    state.seen(&id, &person, &sight).await?;
    let request: VerdictRequest =
        serde_json::from_str(&body).map_err(|_| Refused::Because(RefusalCode::NotUnderstood))?;
    if let Some(room) = &request.room {
        state.check_room(room.as_str(), &person).await?;
    }
    let given = NewVerdict {
        verdict: request.verdict,
        revision: request.revision,
        in_room: request.room.is_some(),
        basis: request.basis,
    };
    let conflict = match state.store.give_verdict(&id, &person, given).await? {
        VerdictOutcome::Recorded => {
            let seen = state.seen(&id, &person, &sight).await?;
            return Ok(sent(StatusCode::OK, &seen.reply()));
        }
        VerdictOutcome::NotFound => return Err(Refused::NotFound),
        VerdictOutcome::AlreadyGiven => VerdictConflict::AlreadyGiven,
        VerdictOutcome::NothingToRevise => VerdictConflict::NothingToRevise,
        VerdictOutcome::BasisChanged => VerdictConflict::BasisChanged {
            candidate: Box::new(state.seen(&id, &person, &sight).await?.into_blind()),
        },
    };
    Ok(sent(StatusCode::CONFLICT, &conflict))
}

/// A draft for `vault propose`. It posts nothing, opens nothing and writes one random reference to
/// the candidate store; asking again gives the same one.
async fn draft(req: HttpRequest, state: State, person: ByPerson) -> Answer {
    let sight = state.sight().await?;
    let id = from_path(&req, "id").ok_or(Refused::NotFound)?;
    let seen = state.seen(&id, &person, &sight).await?;
    let record = seen.record.blind();
    // The latest one: whoever has changed their mind has withdrawn the reason for a proposal.
    let latest = record.own.last().map(|own| own.verdict);
    if latest != Some(Verdict::WorthPursuing) {
        return Err(Refused::Because(RefusalCode::NotWorthPursuing));
    }
    let reference = state.store.proposal_reference(&id, &person).await?;
    let reference = reference.ok_or(Refused::NotFound)?;
    let draft = ProposalDraft::new(&record.question, &reference);
    Ok(sent(StatusCode::OK, &draft))
}

async fn erase_mine(state: State, person: ByPerson) -> Answer {
    state.store.erase_person(&person).await?;
    Ok(HttpResponse::NoContent().finish())
}

/// Whose verdicts an administrator erases. In the body, because addresses get into logs.
#[derive(Deserialize)]
struct ErasePerson {
    person: PublicKey,
}

/// For one who cannot sign any more.
async fn erase_person(req: HttpRequest, state: State, payload: web::Payload) -> Answer {
    let body = signed_body(&req, payload, SMALL_BODY).await?;
    let asked: ErasePerson =
        serde_json::from_str(&body).map_err(|_| Refused::Because(RefusalCode::NotUnderstood))?;
    state.store.erase_person(&asked.person).await?;
    Ok(HttpResponse::NoContent().finish())
}

/// Load a bundle: all that may be loaded of it, or nothing. That some of it was left out is not
/// said.
async fn load(req: HttpRequest, state: State, payload: web::Payload) -> Answer {
    let body = signed_body(&req, payload, MAX_SIGNED_BODY).await?;
    let bundle = Bundle::from_json(&body)?;
    // Nothing of the real corpus, unless the owner has switched on their trial (ADR-2275). From here
    // on a bundle of it is treated as any other.
    if !bundle.run().synthetic && !state.takes_real_bundles() {
        return Err(Refused::Because(RefusalCode::BundleNotSynthetic));
    }
    // Not while a sync runs: what it finds private after the look would still be written. A sync
    // takes minutes, so whoever loads is told to come back and does not wait.
    let turn = state.record.sync_turn.try_lock();
    let _turn = turn.map_err(|_| Refused::Because(RefusalCode::Unavailable))?;
    let sight = state.sight().await?;
    state.store.load(&bundle, &sight).await?;
    Ok(HttpResponse::NoContent().finish())
}
