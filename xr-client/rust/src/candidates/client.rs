//! `CandidateClient`: the questions as GDScript has them.

// gdext's #[godot_api] expands to closures returning its own CallError
// (176 bytes); that generated code is outside this crate's control.
#![allow(clippy::result_large_err)]

use godot::classes::http_client::Method;
use godot::classes::{HttpRequest, INode};
use godot::prelude::*;
use visionclaw_candidate::Verdict;

use super::mark::{Mark, Volume};
use super::state::{Machine, Request};
use super::wording::{self, view};
use crate::binary_protocol::BinaryProtocolClient;
use crate::link_packer::rows12;
use crate::signer::NostrAuth;

/// As long as the decisions card waits (hud_decisions.gd).
const TIMEOUT_SEC: f64 = 10.0;
/// The most of an answer that is read. Twenty questions, or one with its passages, are some tens
/// of kilobytes.
const ANSWER_MAX_BYTES: i32 = 1 << 20;

/// Asks the server for questions, holds the state, and works out the mark. Add it to the tree,
/// `configure` it and tell it of the connection; read `view()` and `question_open()` at `changed`.
///
/// Its child "Http" sends the requests. The scene gives that the server's certificate, as it does
/// every `HTTPRequest` in it (connection_guide.gd).
#[derive(GodotClass)]
#[class(base = Node)]
pub struct CandidateClient {
    base: Base<Node>,
    http: Gd<HttpRequest>,
    origin: String,
    auth: Option<Gd<NostrAuth>>,
    connected: bool,
    machine: Machine,
    mark: Mark,
}

#[godot_api]
impl INode for CandidateClient {
    fn init(base: Base<Node>) -> Self {
        Self {
            base,
            http: HttpRequest::new_alloc(),
            origin: String::new(),
            auth: None,
            connected: false,
            machine: Machine::default(),
            mark: Mark::default(),
        }
    }

    fn enter_tree(&mut self) {
        if self.http.get_parent().is_some() {
            return;
        }
        let mut http = self.http.clone();
        http.set_name("Http");
        http.set_timeout(TIMEOUT_SEC);
        http.set_body_size_limit(ANSWER_MAX_BYTES);
        // A signature is for one address, so it is not taken to another.
        http.set_max_redirects(0);
        http.connect("request_completed", &self.base().callable("_answered"));
        self.base_mut().add_child(&http);
    }
}

impl Drop for CandidateClient {
    fn drop(&mut self) {
        // In the tree it goes with its parent.
        if self.http.is_instance_valid() && self.http.get_parent().is_none() {
            self.http.clone().free();
        }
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
        }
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
        let request = self.machine.give(verdict);
        let sent = request.is_some();
        self.after(request);
        sent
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
        // Anything but a whole answer is none: the status of half of one says nothing.
        let whole = result == i64::from(godot::classes::http_request::Result::SUCCESS.ord());
        let status = if whole { status } else { 0 };
        let text = String::from_utf8_lossy(body.as_slice()).into_owned();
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
            next = if self.send(&request) {
                None
            } else {
                self.machine.answered(0, "")
            };
        }
        self.mark.set_question(self.machine.open_question());
        self.base_mut().emit_signal("changed", &[]);
    }

    fn send(&mut self, request: &Request) -> bool {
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
        let sent = self
            .http
            .request_ex(&url)
            .custom_headers(&headers)
            .method(method)
            .request_data(&request.body)
            .done();
        sent == godot::global::Error::OK
    }
}
