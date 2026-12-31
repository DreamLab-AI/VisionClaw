//! `CandidateClient`: the questions as GDScript has them.

// gdext's #[godot_api] expands to closures returning its own CallError
// (176 bytes); that generated code is outside this crate's control.
#![allow(clippy::result_large_err)]

use godot::classes::http_client::Method;
use godot::classes::{HttpRequest, INode, Timer};
use godot::prelude::*;
use std::time::Instant;
use visionclaw_candidate::{CandidateId, RoomCode, Token, Verdict};

use super::mark::{Mark, Volume};
use super::room::{InRoom, Theirs};
use super::state::{Machine, Request, State};
use super::wording::{self, room_view, view};
use crate::binary_protocol::BinaryProtocolClient;
use crate::link_packer::rows12;
use crate::signer::NostrAuth;

/// As long as the decisions card waits (hud_decisions.gd).
const TIMEOUT_SEC: f64 = 10.0;
/// The most of an answer that is read. Twenty questions, or one with its passages, are some tens
/// of kilobytes.
const ANSWER_MAX_BYTES: i32 = 1 << 20;
/// The room has to leave a question open this long before it is asked for, so that somebody who
/// opens and closes many does not use up the requests this wearer may make in a minute.
const STANDS_STILL_SEC: f64 = 0.4;

/// Asks the server for questions, holds the state, and works out the mark. Add it to the tree,
/// `configure` it and tell it of the connection; read `view()` and `question_open()` at `changed`.
///
/// Its children "Http" and "RoomHttp" send the requests: the wearer's, and those for a question that
/// somebody shows the room, which must not take the place of one of theirs. The scene gives them the
/// server's certificate, as it does every `HTTPRequest` in it (connection_guide.gd).
#[derive(GodotClass)]
#[class(base = Node)]
pub struct CandidateClient {
    base: Base<Node>,
    http: Gd<HttpRequest>,
    room_http: Gd<HttpRequest>,
    /// Runs while the room has to stand still, or has used up what it may make this headset fetch.
    settling: Gd<Timer>,
    origin: String,
    auth: Option<Gd<NostrAuth>>,
    connected: bool,
    machine: Machine,
    room: InRoom,
    mark: Mark,
}

#[godot_api]
impl INode for CandidateClient {
    fn init(base: Base<Node>) -> Self {
        Self {
            base,
            http: HttpRequest::new_alloc(),
            room_http: HttpRequest::new_alloc(),
            settling: Timer::new_alloc(),
            origin: String::new(),
            auth: None,
            connected: false,
            machine: Machine::default(),
            room: InRoom::default(),
            mark: Mark::default(),
        }
    }

    fn enter_tree(&mut self) {
        if self.http.get_parent().is_some() {
            return;
        }
        for (mut http, name, answered) in [
            (self.http.clone(), "Http", "_answered"),
            (self.room_http.clone(), "RoomHttp", "_room_answered"),
        ] {
            http.set_name(name);
            http.set_timeout(TIMEOUT_SEC);
            http.set_body_size_limit(ANSWER_MAX_BYTES);
            // A signature is for one address, so it is not taken to another.
            http.set_max_redirects(0);
            http.connect("request_completed", &self.base().callable(answered));
            self.base_mut().add_child(&http);
        }
        let mut settling = self.settling.clone();
        settling.set_name("Settling");
        settling.set_one_shot(true);
        settling.connect("timeout", &self.base().callable("_ask_for_theirs"));
        self.base_mut().add_child(&settling);
    }
}

/// Frees a child that never came into the tree. One that did goes with its parent, and is not even
/// to be cloned after that.
fn free_unparented<T: GodotClass + Inherits<Node>>(child: &Gd<T>) {
    if child.is_instance_valid() {
        let child: Gd<Node> = child.clone().upcast();
        if child.get_parent().is_none() {
            child.free();
        }
    }
}

impl Drop for CandidateClient {
    fn drop(&mut self) {
        free_unparented(&self.http);
        free_unparented(&self.room_http);
        free_unparented(&self.settling);
    }
}

#[godot_api]
impl CandidateClient {
    /// `view()` or `question_open()` may be different now.
    #[signal]
    fn changed();

    /// `marked_words()` is different now.
    #[signal]
    fn marked();

    /// The server's origin and the NostrAuth that signs for this headset, or null without a key.
    /// Called again with the same it does nothing.
    #[func]
    fn configure(&mut self, http_base: GString, nostr_auth: Option<Gd<NostrAuth>>) {
        let origin = http_base.to_string().trim_end_matches('/').to_string();
        if origin == self.origin && nostr_auth == self.auth {
            return;
        }
        (self.origin, self.auth) = (origin, nostr_auth);
        self.start_anew();
    }

    /// Whether there is a connection. Each new one is asked once whether it has questions.
    #[func]
    fn set_connected(&mut self, connected: bool) {
        if connected != self.connected {
            self.connected = connected;
            self.start_anew();
        }
    }

    /// What to show (`wording::View`); only `{"state": "absent"}` counts where there is no such feature.
    #[func]
    fn view(&self) -> Dictionary {
        let view = view(&self.machine);
        let room = room_view(&self.machine, &self.room);
        let (mut headings, mut texts) = (PackedStringArray::new(), PackedStringArray::new());
        for leaf in &view.leaves {
            headings.push(&leaf.heading);
            texts.push(&leaf.text);
        }
        dict! {
            "state": view.state,
            "label": view.label,
            "place": view.place,
            "question": view.question,
            "note": view.note,
            "headings": headings,
            "texts": texts,
            "own": view.own,
            "can_judge": view.can_judge,
            "is_revision": view.is_revision,
            "can_open": view.can_open,
            "can_close": view.can_close,
            "can_previous": view.can_previous,
            "can_next": view.can_next,
            "can_ask_again": view.can_ask_again,
            "about_button": view.about_button,
            "is_narrowed": view.is_narrowed,
            "more_button": view.more_button,
            "can_read_more": view.can_read_more,
            "room_button": room.button,
            "room_hint": room.hint,
            "room_shown": room.shown,
            "room_note": room.note,
        }
    }

    /// The words of the button for the whole list.
    #[func]
    fn all_words() -> GString {
        GString::from(wording::ALL_QUESTIONS)
    }

    /// The four verdicts as `[written form, words]`, in their order.
    #[func]
    fn verdicts() -> Array<PackedStringArray> {
        let of = |v: &Verdict| PackedStringArray::from(&[v.as_str().into(), v.wording().into()]);
        Verdict::ALL.iter().map(of).collect()
    }

    #[func]
    fn next(&mut self) {
        let request = self.machine.step(true);
        self.after(request);
    }

    #[func]
    fn previous(&mut self) {
        let request = self.machine.step(false);
        self.after(request);
    }

    /// The page of the node selected in the graph, by its name; "" for none. It sends nothing: it only
    /// says which of the questions here are about that page.
    #[func]
    fn select_page(&mut self, page: GString) {
        if self.machine.select_page(Some(page.to_string())) {
            self.base_mut().emit_signal("changed", &[]);
        }
    }

    /// Goes through the questions about that page only, or through all of them. It sends nothing.
    #[func]
    fn show_about(&mut self, about: bool) {
        self.machine.show_about(about);
        self.base_mut().emit_signal("changed", &[]);
    }

    /// Reads the next questions of the list while it is narrowed: the request that "Next" makes at the
    /// end of the whole list.
    #[func]
    fn read_more(&mut self) {
        if let Some(request) = self.machine.read_more() {
            self.after(Some(request));
        }
    }

    /// Opens the question of the list that is shown.
    #[func]
    fn open(&mut self) {
        let request = self.machine.open_item();
        self.after(request);
    }

    /// Back to the list.
    #[func]
    fn close(&mut self) {
        self.machine.close();
        self.after(None);
    }

    #[func]
    fn ask_again(&mut self) {
        let request = self.machine.again();
        self.after(request);
    }

    /// Gives a verdict, by its written form: the first on this question, or a revision after it.
    /// False if none can be given now. Whether a first one was pressed twice is the page's to know.
    #[func]
    fn give(&mut self, verdict: GString) -> bool {
        let Ok(verdict) = verdict.to_string().parse() else {
            return false;
        };
        let request = self.machine.give(verdict, self.room.room());
        let sent = request.is_some();
        self.after(request);
        sent
    }

    // --- the shared room ---------------------------------------------------------------

    /// The shared room the wearer is in now, by its id; "" for none.
    #[func]
    fn set_room(&mut self, room: GString) {
        if self.room.set_room(Token::new(room.to_string()).ok()) {
            self.room_http.cancel_request();
            self.settling.stop();
            self.after_room();
        }
    }

    /// What the others in the room show: the identifier of each question, and who shows it. Anything
    /// that is no identifier is left out.
    #[func]
    fn room_shows(&mut self, ids: PackedStringArray, names: PackedStringArray) {
        let shows = ids.as_slice().iter().zip(names.as_slice());
        let theirs = shows.filter_map(|(id, who)| {
            let id = CandidateId::new(id.to_string()).ok()?;
            let who = who.to_string();
            Some(Theirs { id, who })
        });
        if self.room.heard(theirs.collect(), Instant::now()) {
            self.settling.stop();
            self.after_room();
        }
    }

    /// The room's button: shows it the open question, takes that back, or opens the question that
    /// somebody else shows.
    #[func]
    fn press_room(&mut self) {
        let open = self.machine.open().map(|open| open.id.clone());
        if open.is_some() || self.room.shown().is_some() {
            self.room.toggle(open.as_ref());
            self.after_room();
        } else if let Some(id) = self.room.theirs().map(|t| t.id.clone()) {
            if let Some(request) = self.machine.open_from_room(&id) {
                self.after(Some(request));
            }
        }
    }

    /// The words of the room's button while it opens somebody else's.
    #[func]
    fn open_theirs_words() -> GString {
        GString::from(RoomCode::OpenTheirs.wording())
    }

    /// The question that the room is to be told is open here; "" for none.
    #[func]
    fn shown_question(&self) -> GString {
        GString::from(self.room.shown().map_or("", |id| id.as_str()))
    }

    /// Said beside the verdicts in a room; "" outside one.
    #[func]
    fn recorded_words(&self) -> GString {
        let words = self.room.room().map(|_| RoomCode::Recorded.wording());
        GString::from(words.unwrap_or_default())
    }

    #[func]
    fn _ask_for_theirs(&mut self) {
        while let Some(request) = self.room.ask(Instant::now()) {
            if self.send(self.room_http.clone(), &request) {
                return;
            }
            self.room.answered(0, "", Instant::now());
        }
        self.after_room();
    }

    #[func]
    fn _room_answered(
        &mut self,
        result: i64,
        status: i64,
        _headers: PackedStringArray,
        body: PackedByteArray,
    ) {
        let (status, text) = whole(result, status, &body);
        self.room.answered(status, &text, Instant::now());
        self.after_room();
    }

    /// Something about the room has changed: marks what is open, asks for what is not known yet and
    /// tells the page.
    fn after_room(&mut self) {
        // Where there is no such feature nothing is asked for, whatever the room says.
        let there = *self.machine.state() != State::Absent;
        let wait = self.room.asks_in(Instant::now()).filter(|_| there);
        if let Some(wait) = wait {
            if self.settling.is_inside_tree() && self.settling.is_stopped() {
                let wait = wait.as_secs_f64().max(STANDS_STILL_SEC);
                self.settling.start_ex().time_sec(wait).done();
            }
        }
        let own = self.machine.open_question();
        let theirs = self.room.question().filter(|_| there);
        self.mark.set_question(own.or(theirs));
        self.base_mut().emit_signal("changed", &[]);
    }

    // --- the mark --------------------------------------------------------------------

    /// Whether a question is open, so that `follow` has something to do.
    #[func]
    fn question_open(&self) -> bool {
        self.mark.is_on()
    }

    /// Follows the question's nodes in the volumes that are shown: for each its
    /// BinaryProtocolClient, its content's place, its pack slot and its node radius. `sizes` are the
    /// smallest and the largest node as shares of that. True if the mark is to be drawn anew.
    #[func]
    fn follow(
        &mut self,
        clients: VariantArray,
        xfs: VariantArray,
        slots: PackedInt64Array,
        radii: PackedFloat32Array,
        sizes: Vector2,
    ) -> bool {
        let owners: Vec<_> = clients
            .iter_shared()
            .map(|c| c.try_to::<Gd<BinaryProtocolClient>>().ok())
            .collect();
        let binds: Vec<_> = owners
            .iter()
            .map(|c| c.as_ref().map(|c| c.bind()))
            .collect();
        let volumes: Vec<Volume> = binds
            .iter()
            .enumerate()
            .filter_map(|(i, client)| {
                Some(Volume {
                    store: client.as_ref()?.render_store(),
                    slot: *slots.as_slice().get(i)?,
                    xf: rows12(&xfs.get(i)?.try_to::<Transform3D>().ok()?),
                    node_radius: *radii.as_slice().get(i)?,
                    sizes: (sizes.x, sizes.y),
                })
            })
            .collect();
        let marked = self.mark.pages_marked();
        let changed = self.mark.update(&volumes);
        drop(volumes);
        drop(binds);
        if self.mark.pages_marked() != marked {
            self.base_mut().emit_signal("marked", &[]);
        }
        changed
    }

    /// The MultiMesh buffer of the mark: a transform and custom data, 16 floats a glyph.
    #[func]
    fn mark_buffer(&self) -> PackedFloat32Array {
        PackedFloat32Array::from(self.mark.buffer())
    }

    /// The box round the mark, in the world.
    #[func]
    fn mark_bounds(&self) -> Aabb {
        let Some((low, high)) = self.mark.bounds() else {
            return Aabb::default();
        };
        let low = Vector3::from_array(low);
        Aabb::new(low, Vector3::from_array(high) - low)
    }

    /// How many of the open question's pages are marked, in words; "" without one.
    #[func]
    fn marked_words(&self) -> GString {
        let (marked, of) = self.mark.pages_marked();
        GString::from(wording::marked(marked, of))
    }

    /// Times the mark was placed, for the tests.
    #[func]
    fn times_placed(&self) -> i64 {
        self.mark.times_placed() as i64
    }

    // --- requests --------------------------------------------------------------------

    #[func]
    fn _answered(
        &mut self,
        result: i64,
        status: i64,
        _headers: PackedStringArray,
        body: PackedByteArray,
    ) {
        let (status, text) = whole(result, status, &body);
        let request = self.machine.answered(status, &text);
        self.after(request);
    }

    fn start_anew(&mut self) {
        let asks = self.connected && !self.origin.is_empty() && self.auth.is_some();
        let request = if asks {
            Some(self.machine.connected())
        } else {
            self.machine.disconnected();
            None
        };
        self.after(request);
    }

    /// Sends what the machine asks for, marks what is open and tells the page.
    fn after(&mut self, request: Option<Request>) {
        if !self.machine.is_waiting() || request.is_some() {
            // An answer that nobody waits for any more.
            self.http.cancel_request();
        }
        let mut next = request;
        while let Some(request) = next {
            next = if self.send(self.http.clone(), &request) {
                None
            } else {
                self.machine.answered(0, "")
            };
        }
        self.room.tidy(self.machine.opened());
        self.after_room();
    }

    fn send(&self, mut http: Gd<HttpRequest>, request: &Request) -> bool {
        let Some(auth) = &self.auth else {
            return false;
        };
        let url = format!("{}{}", self.origin, request.path);
        let signed =
            auth.bind()
                .signer()
                .nip98_http_authorization(&url, request.method, &request.body);
        let mut headers = PackedStringArray::new();
        headers.push(&format!("Authorization: {signed}"));
        let method = if request.method == "GET" {
            Method::GET
        } else {
            headers.push("Content-Type: application/json");
            Method::POST
        };
        let sent = http
            .request_ex(&url)
            .custom_headers(&headers)
            .method(method)
            .request_data(&request.body)
            .done();
        sent == godot::global::Error::OK
    }
}

/// Status and text of an answer. Anything but a whole one is none: the status of half of one says
/// nothing.
fn whole(result: i64, status: i64, body: &PackedByteArray) -> (i64, String) {
    let whole = result == i64::from(godot::classes::http_request::Result::SUCCESS.ord());
    let text = String::from_utf8_lossy(body.as_slice()).into_owned();
    (if whole { status } else { 0 }, text)
}
