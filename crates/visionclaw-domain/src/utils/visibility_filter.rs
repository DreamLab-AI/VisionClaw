//! Owner-pubkey visibility drop-set (ADR-060, ADR-059 §Phase-4).
//!
//! Pure, framework-free implementation of the binary-position-encoder
//! visibility filter. The handler layer (`socket_flow_handler::position_updates`)
//! owns the env-flag gate (`PUBKEY_VISIBILITY_FILTER`, default ON — secure by
//! default; opt out with 0/false/off/no) and the wire
//! encoding; this module owns the load-bearing set logic so it is unit-testable
//! without linking the CUDA-bearing monolith.
//!
//! ADR-059 §6 filter clause, evaluated per caller:
//! ```text
//! KEEP  WHERE visibility = 'public' OR owner_pubkey = $session_pubkey
//! DROP  everything else  (private-of-others, or private-when-anonymous)
//! ```
//! Filtering is **fail-closed**: a missing session pubkey drops every private
//! node (public-only graph), matching ADR-050 §Visibility transitions.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hash, Hasher, RandomState};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use unicode_normalization::UnicodeNormalization;

use crate::models::graph::GraphData;
use crate::models::metadata::Metadata;
use crate::models::node::Node;
use crate::utils::page_links;
use crate::utils::withheld_names::{withheld_names, WithheldNames};

/// Node metadata key carrying the ADR-050 public flag (`"true"`, case-insensitive, means public).
pub const PUBLIC_METADATA_KEY: &str = "public";
/// Node metadata key carrying the ADR-050 owner pubkey of a private node.
pub const OWNER_PUBKEY_METADATA_KEY: &str = "owner_pubkey";

/// Env flag gating the drop-set filter. Default ON (secure by default); opt out with
/// `0` / `false` / `off` / `no`.
pub const PUBKEY_VISIBILITY_FILTER_ENV: &str = "PUBKEY_VISIBILITY_FILTER";

/// Parse the flag. Absent or unrecognised means ON: the filter fails closed.
pub fn parse_visibility_flag(raw: Option<&str>) -> bool {
    match raw {
        Some(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "off" | "no"
        ),
        None => true,
    }
}

/// Whether the filter is enabled, read once from the environment. Every position path (connect
/// sync, snapshot request AND the live broadcast) must consult this one function.
pub fn filter_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        parse_visibility_flag(std::env::var(PUBKEY_VISIBILITY_FILTER_ENV).ok().as_deref())
    })
}

/// Per-node visibility metadata (ADR-050 primitives) projected onto the wire id.
///
/// `wire_id` is the flagged/opaque id exactly as it appears in the `(id, data)`
/// pairs the encoder consumes, so a computed drop set can be matched directly
/// against those pairs with no further translation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeVisibility {
    /// Flagged/opaque wire id as it appears in the `(id, data)` pair.
    pub wire_id: u32,
    /// `true` when the node is public (ADR-050 `visibility = 'public'`).
    pub is_public: bool,
    /// ADR-050 `owner_pubkey`, when known. `None` ⇒ owner unknown ⇒ treated as
    /// not-owned-by-caller (fail-closed).
    pub owner_pubkey: Option<String>,
}

impl NodeVisibility {
    /// Convenience constructor for a public node (no owner needed).
    pub fn public(wire_id: u32) -> Self {
        Self {
            wire_id,
            is_public: true,
            owner_pubkey: None,
        }
    }

    /// Convenience constructor for a private node with a known owner.
    pub fn private_owned_by(wire_id: u32, owner_pubkey: impl Into<String>) -> Self {
        Self {
            wire_id,
            is_public: false,
            owner_pubkey: Some(owner_pubkey.into()),
        }
    }

    /// Convenience constructor for a private node whose owner is unknown.
    pub fn private_unowned(wire_id: u32) -> Self {
        Self {
            wire_id,
            is_public: false,
            owner_pubkey: None,
        }
    }

    /// Project a graph node's visibility from its metadata map: public iff `public` is `"true"`
    /// (case-insensitive), owner from `owner_pubkey`. This is the only reading of those keys;
    /// every wire path (REST graph reads, `/wss` `initialGraphLoad`, the position drop set) goes
    /// through it.
    pub fn of_node(node: &Node) -> Self {
        let is_public = node
            .metadata
            .get(PUBLIC_METADATA_KEY)
            .is_some_and(|v| v.eq_ignore_ascii_case("true"));
        Self {
            wire_id: node.id,
            is_public,
            owner_pubkey: if is_public {
                None
            } else {
                node.metadata.get(OWNER_PUBKEY_METADATA_KEY).cloned()
            },
        }
    }

    /// Whether this node may reach a caller holding `session_pubkey` (`None` means anonymous).
    #[inline]
    pub fn is_visible_to(&self, session_pubkey: Option<&str>) -> bool {
        !self.is_dropped_for(session_pubkey)
    }

    /// Whether this node must be dropped for the given caller.
    ///
    /// Keep iff public, or owned by the caller. Everything else drops.
    #[inline]
    fn is_dropped_for(&self, session_pubkey: Option<&str>) -> bool {
        if self.is_public {
            return false;
        }
        match (session_pubkey, self.owner_pubkey.as_deref()) {
            // Caller is authenticated and owns this private node ⇒ keep.
            (Some(caller), Some(owner)) => caller != owner,
            // Anonymous caller, or unknown owner ⇒ drop (fail-closed).
            _ => true,
        }
    }
}

/// Compute the caller's private-opaque-id drop set per ADR-059 §6.
///
/// Returns the set of `wire_id`s that must **not** reach the wire for a caller
/// holding `session_pubkey` (`None` ⇒ anonymous ⇒ every private node drops).
pub fn compute_private_opaque_ids(
    nodes: &[NodeVisibility],
    session_pubkey: Option<&str>,
) -> HashSet<u32> {
    nodes
        .iter()
        .filter(|n| n.is_dropped_for(session_pubkey))
        .map(|n| n.wire_id)
        .collect()
}

/// Whether `node` may reach a caller holding `session_pubkey` when the filter is on.
///
/// ADR-059 §6: public, or private and owned by the caller. Fails closed for an anonymous caller
/// and for a private node with no known owner.
#[inline]
pub fn node_is_visible(node: &Node, session_pubkey: Option<&str>) -> bool {
    NodeVisibility::of_node(node).is_visible_to(session_pubkey)
}

/// The part of `graph` a caller may see: the visible nodes, the edges with **both** endpoints
/// visible, and the metadata entries of the visible nodes only.
///
/// `filter_on == false` returns `graph` unchanged (the explicit `PUBKEY_VISIBILITY_FILTER=0`
/// opt-out). With the filter on, a metadata entry is kept only when a visible node names it, so a
/// metadata row with no node fails closed. When nothing would be removed the input `Arc` is
/// returned without copying.
pub fn visible_subgraph(
    graph: &Arc<GraphData>,
    session_pubkey: Option<&str>,
    filter_on: bool,
) -> Arc<GraphData> {
    if !filter_on {
        return Arc::clone(graph);
    }
    subgraph_where(graph, |n| node_is_visible(n, session_pubkey))
}

/// Whether any node of `graph` is hidden from this caller. A view can be another graph than the
/// whole one only because a text in it lost a link; this tells the two apart.
pub fn hides_nodes(graph: &GraphData, session_pubkey: Option<&str>, filter_on: bool) -> bool {
    filter_on
        && !graph
            .nodes
            .iter()
            .all(|n| node_is_visible(n, session_pubkey))
}

/// The part of `graph` whose nodes satisfy `keep`, without the names of the others: the rules of
/// [`visible_subgraph`] for a reader who decides differently which nodes stay.
pub fn subgraph_where(graph: &Arc<GraphData>, keep: impl Fn(&Node) -> bool) -> Arc<GraphData> {
    subgraph_without(graph, keep, withheld_names())
}

/// [`subgraph_where`] with the names of the pages that are not in the graph passed in.
pub fn subgraph_without(
    graph: &Arc<GraphData>,
    keep: impl Fn(&Node) -> bool,
    withheld: Arc<WithheldNames>,
) -> Arc<GraphData> {
    let keeps: Vec<bool> = graph.nodes.iter().map(keep).collect();
    let kept = || graph.nodes.iter().zip(&keeps).filter(|(_, keep)| **keep);
    let kept_metadata_ids: HashSet<&str> = kept().map(|(n, _)| n.metadata_id.as_str()).collect();
    let nothing_removed = keeps.iter().all(|keep| *keep)
        && graph
            .metadata
            .keys()
            .all(|k| kept_metadata_ids.contains(k.as_str()))
        && graph
            .id_to_metadata
            .values()
            .all(|m| kept_metadata_ids.contains(m.as_str()));
    if nothing_removed && withheld.is_empty() {
        return Arc::clone(graph);
    }
    let sight = hasher().hash_one(&keeps);
    if let Some(view) = KEPT_VIEWS.find(|v| v.is_of(graph, sight, &withheld)) {
        return view.view.unwrap_or_else(|| Arc::clone(graph));
    }

    let texts = Texts::of(graph, &keeps, &kept_metadata_ids, &withheld);
    // The same graph again where no text changes either: callers take that for the whole view.
    let same = nothing_removed && texts.nodes.is_empty() && texts.rows.is_empty();
    let view = (!same).then(|| {
        let kept_ids: HashSet<u32> = kept().map(|(n, _)| n.id).collect();
        Arc::new(GraphData {
            numbering: graph.numbering,
            nodes: graph
                .nodes
                .iter()
                .enumerate()
                .filter(|(at, _)| keeps[*at])
                .map(|(at, n)| {
                    let mut n = n.clone();
                    if let Some(changes) = texts.nodes.get(&at) {
                        apply(&mut n, changes);
                    }
                    n
                })
                .collect(),
            edges: graph
                .edges
                .iter()
                .filter(|e| kept_ids.contains(&e.source) && kept_ids.contains(&e.target))
                .cloned()
                .collect(),
            metadata: graph
                .metadata
                .iter()
                .filter(|(k, _)| kept_metadata_ids.contains(k.as_str()))
                .map(|(k, v)| {
                    let mut v = v.clone();
                    if texts.rows.contains(k) {
                        texts.names.scrub_row(&mut v);
                    }
                    (k.clone(), v)
                })
                .collect(),
            id_to_metadata: graph
                .id_to_metadata
                .iter()
                .filter(|(_, m)| kept_metadata_ids.contains(m.as_str()))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        })
    });
    KEPT_VIEWS.keep(
        KeptView {
            graph: Arc::downgrade(graph),
            sight,
            withheld,
            view: view.clone(),
        },
        |v| v.graph.strong_count() > 0,
    );
    view.unwrap_or_else(|| Arc::clone(graph))
}

/// The few things asked for last, of those that are asked for again and again.
struct Recent<T>(Mutex<Vec<T>>);

impl<T: Clone> Recent<T> {
    /// Enough for the anonymous reader and a few others, before and after a change.
    const MOST: usize = 8;

    fn find(&self, is_it: impl Fn(&T) -> bool) -> Option<T> {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let at = kept.iter().position(is_it)?;
        kept[..=at].rotate_right(1);
        kept.first().cloned()
    }

    /// Keep `one`, and of the others those that are still `of_use`.
    fn keep(&self, one: T, of_use: impl Fn(&T) -> bool) {
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        kept.retain(of_use);
        kept.insert(0, one);
        kept.truncate(Self::MOST);
    }
}

/// A view that was worked out, for as long as its graph is there unchanged. It does not hold the
/// graph: a change in place makes another graph of it, and this one is not found any more.
#[derive(Clone)]
struct KeptView {
    graph: Weak<GraphData>,
    /// Which nodes stay.
    sight: u64,
    withheld: Arc<WithheldNames>,
    /// `None`: the graph itself.
    view: Option<Arc<GraphData>>,
}

static KEPT_VIEWS: Recent<KeptView> = Recent(Mutex::new(Vec::new()));

impl KeptView {
    fn is_of(&self, graph: &Arc<GraphData>, sight: u64, withheld: &Arc<WithheldNames>) -> bool {
        std::ptr::eq(self.graph.as_ptr(), Arc::as_ptr(graph))
            && self.sight == sight
            && Arc::ptr_eq(&self.withheld, withheld)
    }
}

/// What the texts of a graph lose for one sight of it. Kept while the texts are the same: the
/// layout moves the nodes many times a second and changes no text.
#[derive(Clone)]
struct Texts {
    names: Arc<PageNames>,
    /// By the place of the node in the graph.
    nodes: Arc<HashMap<usize, Vec<Change>>>,
    /// The keys of the metadata rows that change.
    rows: Arc<HashSet<String>>,
}

static KEPT_TEXTS: Recent<(u64, Arc<WithheldNames>, Texts)> = Recent(Mutex::new(Vec::new()));

impl Texts {
    fn of(
        graph: &GraphData,
        keeps: &[bool],
        kept_metadata_ids: &HashSet<&str>,
        withheld: &Arc<WithheldNames>,
    ) -> Self {
        let print = fingerprint(graph, keeps);
        if let Some((_, _, texts)) =
            KEPT_TEXTS.find(|(of, names, _)| *of == print && Arc::ptr_eq(names, withheld))
        {
            return texts;
        }
        let names = PageNames::new(graph, keeps, kept_metadata_ids, Arc::clone(withheld));
        let nodes = graph.nodes.iter().enumerate().filter(|(at, _)| keeps[*at]);
        let rows = graph.metadata.iter();
        let texts = Self {
            nodes: Arc::new(
                nodes
                    .map(|(at, n)| (at, names.changes(n)))
                    .filter(|(_, changes)| !changes.is_empty())
                    .collect(),
            ),
            rows: Arc::new(
                rows.filter(|(k, _)| kept_metadata_ids.contains(k.as_str()))
                    .filter(|(_, row)| names.scrub_row(&mut (*row).clone()))
                    .map(|(k, _)| k.clone())
                    .collect(),
            ),
            names: Arc::new(names),
        };
        KEPT_TEXTS.keep((print, Arc::clone(withheld), texts.clone()), |_| true);
        texts
    }
}

/// One set of keys for the whole process, unknown outside it.
fn hasher() -> &'static RandomState {
    static HASHER: OnceLock<RandomState> = OnceLock::new();
    HASHER.get_or_init(RandomState::new)
}

/// A number for every text of `graph` and for which nodes stay. Two graphs that differ in no more
/// than places and measures have the same one.
fn fingerprint(graph: &GraphData, keeps: &[bool]) -> u64 {
    // The order of a map's entries means nothing.
    fn entries<'a, V: Hash + 'a>(map: impl Iterator<Item = (&'a String, V)>) -> u64 {
        map.fold(0u64, |sum, entry| {
            sum.wrapping_add(hasher().hash_one(entry))
        })
    }
    let mut print = hasher().build_hasher();
    for (node, keep) in graph.nodes.iter().zip(keeps) {
        let texts = (&node.metadata_id, &node.label, &node.group);
        (keep, texts, &node.owl_class_iri).hash(&mut print);
        entries(node.metadata.iter()).hash(&mut print);
        node.user_data
            .as_ref()
            .map(|data| entries(data.iter()))
            .hash(&mut print);
    }
    entries(graph.metadata.iter().map(|(key, row)| {
        let lists = (&row.is_subclass_of, &row.belongs_to_domain);
        let texts = row_texts(row).map(|text| text.map(String::as_str));
        let topics = entries(row.topic_counts.iter());
        (key, (&row.file_name, lists, texts, topics))
    }))
    .hash(&mut print);
    print.finish()
}

/// Takes the links to pages a caller may not see out of text that is not in the graph: a page as
/// written, a class description. The same rule as in [`visible_subgraph`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HiddenLinks(Arc<PageNames>);

impl HiddenLinks {
    /// The rule for a caller of `graph`; `None` when nothing is hidden from them.
    pub fn for_caller(
        graph: &GraphData,
        session_pubkey: Option<&str>,
        filter_on: bool,
    ) -> Option<Self> {
        Self::for_caller_without(graph, session_pubkey, filter_on, withheld_names())
    }

    /// [`Self::for_caller`] with the names of the pages that are not in the graph passed in.
    pub fn for_caller_without(
        graph: &GraphData,
        session_pubkey: Option<&str>,
        filter_on: bool,
        withheld: Arc<WithheldNames>,
    ) -> Option<Self> {
        if !filter_on {
            return None;
        }
        let keeps = graph.nodes.iter();
        let keeps: Vec<bool> = keeps.map(|n| node_is_visible(n, session_pubkey)).collect();
        let kept = graph.nodes.iter().zip(&keeps).filter(|(_, keep)| **keep);
        let kept_metadata_ids = kept.map(|(n, _)| n.metadata_id.as_str()).collect();
        let names = Texts::of(graph, &keeps, &kept_metadata_ids, &withheld).names;
        let any = !names.hidden.full.is_empty() || !names.withheld.is_empty();
        any.then_some(Self(names))
    }

    /// `text` without the links to hidden pages.
    pub fn cut(&self, text: &str) -> String {
        self.0.scrub_links(text)
    }

    /// [`Self::cut`] for a single value, which may be a list in JSON: what is left of it, empty if
    /// it was nothing but links. `None` if it stays as it is.
    pub fn cut_value(&self, value: &str) -> Option<String> {
        self.0.cut_value(value)
    }

    /// Whether a class IRI with this slug is made of the name of a hidden page, and no page the
    /// caller sees can have given it. Without a complete record every slug is that no visible page
    /// has.
    ///
    /// Where the link is on record that the IRI was made of ([`WithheldNames::with_written`]), the
    /// IRI goes with the link, and only the slug of a hidden page itself hides it beside that.
    ///
    /// Without one the slug is all there is: `note-heading` can be of `[[Note#Heading]]`, and
    /// `folder-note` of a path. So it is searched for the names of hidden pages, at its beginning
    /// and behind a folder. Other words before a name are of another name: `Open Secret Plan` is
    /// not `Secret Plan`. A folder counts whoever may see what is in it; else a private one would
    /// name its notes. No name counts that is part of a longer one of a visible page:
    /// `public-page-heading` is of `Public Page`, also if there is a hidden `Public`.
    pub fn hides_slug(&self, slug: &str) -> bool {
        let names = &self.0;
        if names.visible.has_slug(slug) {
            return false;
        }
        if !names.withheld.is_complete() {
            return true;
        }
        let is_hidden =
            |part: &str| names.hidden.has_slug(part) || names.withheld.names.has_slug(part);
        let written = names.withheld.written_as(slug);
        if !written.is_empty() {
            let goes = |target: &String| names.cut(&format!("[[{target}]]")).is_some();
            return is_hidden(slug) || written.iter().any(goes);
        }
        let mut words: Vec<(usize, usize)> = Vec::new();
        let mut start = 0;
        for word in slug.split('-') {
            words.push((start, start + word.len()));
            start += word.len() + 1;
        }
        let count = words.len();
        let part = |first: usize, last: usize| &slug[words[first].0..words[last].1];
        let length = |first: usize, last: usize| words[last].1 - words[first].0;
        let hidden = |first, last| is_hidden(part(first, last));
        let visible = |first, last| {
            // No part that is longer than every name has to be looked at.
            let starts = (0..=first).rev();
            let mut starts = starts.take_while(|a| length(*a, last) <= names.longest_visible);
            starts.any(|a| {
                let ends = (last..count).take_while(|b| length(a, *b) <= names.longest_visible);
                ends.map(|b| part(a, b))
                    .any(|part| names.visible.has_slug(part))
            })
        };
        let hides_from = |first: usize| {
            let mut ends =
                (first..count).take_while(|last| length(first, *last) <= names.longest_hidden);
            ends.any(|last| hidden(first, last) && !visible(first, last))
        };
        let folders = (1..count).take_while(|first| length(0, first - 1) <= names.longest_folder);
        let mut behind = folders.filter(|first| names.is_folder(part(0, first - 1)));
        hides_from(0) || behind.any(hides_from)
    }

    /// The names of the hidden pages as `spell` writes them, without those a visible page has too.
    /// For whole names; a part of a page is not looked for, unlike in [`Self::hides_slug`].
    pub fn hidden_names(&self, spell: impl Fn(&str) -> String) -> HashSet<String> {
        let spelt = |names: &Names| -> HashSet<String> {
            let all = names.full.iter().chain(&names.short).chain(&names.lossy);
            all.map(|name| spell(name)).collect()
        };
        let visible = spelt(&self.0.visible);
        let mut hidden = spelt(&self.0.hidden);
        hidden.extend(spelt(&self.0.withheld.names));
        hidden.retain(|name| !name.is_empty() && !visible.contains(name));
        hidden
    }

    /// Take the links to hidden pages out of every text of `node`, as in a view.
    pub fn scrub_node(&self, node: &mut Node) {
        let changes = self.0.changes(node);
        apply(node, &changes);
    }

    /// Take the links to hidden pages out of every text of a metadata row, as in a view.
    pub fn scrub_row(&self, row: &mut Metadata) {
        self.0.scrub_row(row);
    }
}

/// Node metadata key with the page's address on the website: written by its author, or made of its
/// title.
pub const SLUG_KEY: &str = "slug";

/// Node metadata key with the page's other names (frontmatter `aliases`), a JSON list.
pub const ALIASES_KEY: &str = "aliases";

/// A page's name without what may stand around it: the old `___` for `/`, a leading `/`, `./` or
/// `../`, `.md`; in one case.
pub fn page_key(name: &str) -> String {
    bare(&page_links::same_letters(&name.replace("___", "/"))).to_string()
}

/// The [`page_key`] of a link target, however it is encoded.
pub fn name_key(target: &str) -> String {
    page_key(&page_links::decode(target).unwrap_or_else(|| target.to_string()))
}

/// [`page_key`] with the letters as they are.
fn bare(name: &str) -> &str {
    let mut key = name.trim();
    while let Some(rest) = ["../", "./", "/"].iter().find_map(|p| key.strip_prefix(p)) {
        key = rest;
    }
    let key = key.trim_end_matches('/').trim_end_matches(".md");
    key.trim()
}

/// The slugs that links to `name` got which were not decoded first: a slug knows neither the forms
/// of a letter nor an encoding. Only those that differ from the slug of the name itself.
fn slugs_as_linked(name: &str) -> HashSet<String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.~/".contains(c);
    if name.chars().all(plain) {
        return HashSet::new();
    }
    // Most names: there is one code, that of a blank.
    if name.chars().all(|c| plain(c) || c == ' ') {
        return HashSet::from([vault_core::slug::slugify(&name.replace(' ', "%20"))]);
    }
    let mut forms = vec![name.to_string()];
    if !name.is_ascii() {
        // The code of a letter depends on its case.
        forms = [name.to_string(), name.to_lowercase()]
            .iter()
            .flat_map(|name| [name.nfc().collect(), name.nfd().collect()])
            .collect();
    }
    let encoded = |form: &String| {
        let parts: Vec<_> = form.split('/').map(urlencoding::encode).collect();
        parts.join("/")
    };
    let spelt: HashSet<String> = forms
        .iter()
        .flat_map(|form| [form.replace(' ', "%20"), encoded(form)])
        .chain(forms.iter().filter(|form| !form.is_ascii()).cloned())
        .collect();
    let slugs = spelt.iter().map(|name| vault_core::slug::slugify(name));
    slugs.filter(|slug| !slug.is_empty()).collect()
}

/// Whether a name was written as a link to another page.
fn holds_link(name: &str) -> bool {
    name.contains("[[") || name.contains("](")
}

/// The slug of a page key, as `vault_core::slug::slugify` makes it. `None` for a name with letters
/// outside ASCII: the slug would drop them, and other names would share what is left.
fn slug_of(key: &str) -> Option<String> {
    let mut slug = String::with_capacity(key.len());
    for c in key.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if c.is_alphanumeric() {
            return None;
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    (!slug.is_empty()).then(|| slug.to_string())
}

/// `a/b/c`, `b/c`, `c`. An IRI has no such parts.
fn path_ends(key: &str) -> impl Iterator<Item = &str> {
    let whole = key.contains("://");
    std::iter::successors(Some(key), move |k| {
        k.split_once('/').map(|(_, end)| end).filter(|_| !whole)
    })
    .filter(|k| !k.is_empty())
}

/// The scheme of an address, in lower case. One letter is a drive, and a blank follows the colon
/// of a title.
fn scheme_of(target: &str) -> Option<String> {
    let (scheme, rest) = target.split_once(':')?;
    let is_scheme = scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        && !rest.starts_with(char::is_whitespace);
    is_scheme.then(|| scheme.to_ascii_lowercase())
}

/// What may name a page in an address of the vault: `Page` in `obsidian://open?file=Page` and
/// `file:///vault/Page.md`, each part of the path and each value.
fn address_parts(address: &str) -> Vec<String> {
    let address = address.split_once(':').map_or("", |(_, rest)| rest);
    let address = address.strip_prefix("//").map_or(address, |rest| {
        rest.find(['/', '?']).map_or("", |end| &rest[end..])
    });
    let mut parts = Vec::new();
    for part in address.split(['/', '?', '#']) {
        parts.push(part.to_string());
        let mut value: Option<String> = None;
        for pair in part.split('&') {
            match (pair.split_once('='), &mut value) {
                (Some((_, new)), _) => parts.extend(value.replace(new.to_string())),
                // `file=R&D`: no key of its own, so it may belong to the value before.
                (None, Some(value)) => {
                    parts.extend([pair.to_string(), value.clone()]);
                    value.push('&');
                    value.push_str(pair);
                }
                (None, None) => parts.push(pair.to_string()),
            }
        }
        parts.extend(value);
    }
    parts
}

/// Schemes without `//` that lead out of the vault whatever its pages are called.
const OUTSIDE_SCHEMES: [&str; 6] = ["mailto", "tel", "data", "doi", "urn", "javascript"];

/// Whether `target` starts with a host: `www.…` or `//host.tld`.
fn has_host(target: &str) -> bool {
    let host = target.strip_prefix("//").unwrap_or(target);
    let host = host.split('/').next().unwrap_or(host);
    let www = host
        .get(..4)
        .is_some_and(|w| w.eq_ignore_ascii_case("www."));
    www || (target.starts_with("//") && host.contains('.'))
}

/// How many folders above a page a link may name.
const MAX_FOLDERS: usize = 32;

/// The names of a set of pages, as [`page_key`]s.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Names {
    /// Identities, titles and IRIs.
    full: HashSet<String>,
    /// What several pages can easily share: file name without its folder, slug, alias.
    short: HashSet<String>,
    /// Slugs that only count for class IRIs, which are made of them: those of names with letters
    /// outside ASCII, which lose these letters ([`slug_of`] does not count them), and
    /// [`slugs_as_linked`].
    lossy: HashSet<String>,
    /// The folders of the pages, as a class IRI made of a path has them: `b-c` for `a/b/c/Page`.
    folders: HashSet<String>,
    /// The paths of folders that `folders` has, as most pages share theirs.
    folders_read: HashSet<String>,
}

impl Names {
    fn insert_slug(&mut self, key: &str) {
        // A page titled `[[Other]]` is not called `Other`.
        if holds_link(key) {
            return;
        }
        if let Some(slug) = slug_of(key) {
            self.short.insert(slug);
        } else {
            let slug = vault_core::slug::slugify(key);
            self.lossy
                .extend(Some(slug).filter(|slug| !slug.is_empty()));
        }
    }

    fn insert_slugs_as_linked(&mut self, name: &str) {
        if !holds_link(name) {
            self.lossy.extend(slugs_as_linked(bare(name)));
        }
    }

    /// Every run of the folders above the page at `path`: a link may name only some of them.
    fn insert_folders(&mut self, path: &str) {
        let path = path.replace("___", "/");
        let folder = bare(&path)
            .rsplit_once('/')
            .map_or("", |(folder, _)| folder);
        if folder.is_empty() || folder.contains("://") || self.folders_read.contains(folder) {
            return;
        }
        self.folders_read.insert(folder.to_string());
        let parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
        let parts = &parts[parts.len().saturating_sub(MAX_FOLDERS)..];
        for first in 0..parts.len() {
            for last in first..parts.len() {
                let run = parts[first..=last].join("/");
                self.folders.extend(slugs_as_linked(&run));
                self.folders
                    .insert(vault_core::slug::slugify(&page_key(&run)));
            }
        }
        // Letters outside ASCII alone leave no slug, and nothing stands before the name then.
        self.folders.remove("");
    }

    fn longest_folder(&self) -> usize {
        self.folders.iter().map(String::len).max().unwrap_or(0)
    }

    /// The length of the longest one that [`Self::has_slug`] knows, in bytes.
    fn longest(&self) -> usize {
        let all = self.full.iter().chain(&self.short).chain(&self.lossy);
        all.map(String::len).max().unwrap_or(0)
    }

    fn has_slug(&self, slug: &str) -> bool {
        self.full.contains(slug) || self.short.contains(slug) || self.lossy.contains(slug)
    }

    /// Both as it is written and with blanks, `_` and `-` alike.
    fn insert(names: &mut HashSet<String>, key: String) {
        let blanks = page_links::same_blanks(&key);
        names.extend([key, blanks].into_iter().filter(|k| !k.is_empty()));
    }

    pub(super) fn is_empty(&self) -> bool {
        self.full.is_empty() && self.short.is_empty()
    }

    pub(super) fn add(&mut self, name: &str) {
        let key = page_key(name);
        self.insert_slug(&key);
        self.insert_slugs_as_linked(&name.replace("___", "/"));
        Self::insert(&mut self.full, key);
    }

    pub(super) fn add_short(&mut self, name: &str) {
        let key = page_key(name);
        self.insert_slug(&key);
        self.insert_slugs_as_linked(&name.replace("___", "/"));
        Self::insert(&mut self.short, key);
    }

    pub(super) fn add_path(&mut self, path: &str) {
        self.add(path);
        self.insert_folders(path);
        for end in path_ends(&page_key(path)).skip(1) {
            self.add_short(end);
        }
        // The key has lost the case, which an encoded letter has.
        for end in path_ends(bare(&path.replace("___", "/"))).skip(1) {
            self.insert_slugs_as_linked(end);
        }
    }

    fn add_node(&mut self, node: &Node) {
        self.add_path(&node.metadata_id);
        self.add(&node.label);
        if let Some(iri) = &node.owl_class_iri {
            self.add(iri);
        }
        // A page titled `[[Other]]` has the slug of `Other`, and is still not called that.
        let named = !holds_link(&node.label);
        for (key, value) in &node.metadata {
            match key.as_str() {
                "source_file" | "file_name" => self.add_path(value),
                "page_iri" | "class_iri" => self.add(value),
                SLUG_KEY if named => self.add_short(value),
                ALIASES_KEY => {
                    let aliases: Vec<String> = serde_json::from_str(value).unwrap_or_default();
                    aliases.iter().for_each(|alias| self.add_short(alias));
                }
                _ => {}
            }
        }
    }
}

/// The page names a caller may and may not see, for scrubbing references inside visible
/// rows and nodes (ADR-060 M1), in every form a page can be named by.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PageNames {
    visible: Names,
    hidden: Names,
    /// Of the pages that are not in the graph at all.
    withheld: Arc<WithheldNames>,
    /// [`Names::longest`] of `visible`.
    longest_visible: usize,
    /// [`Names::longest`] of `hidden` and `withheld`.
    longest_hidden: usize,
    /// [`Names::longest_folder`] of all three.
    longest_folder: usize,
}

impl PageNames {
    fn new(
        graph: &GraphData,
        keeps: &[bool],
        kept_metadata_ids: &HashSet<&str>,
        withheld: Arc<WithheldNames>,
    ) -> Self {
        let mut visible = Names::default();
        let mut hidden = Names::default();
        for (n, keep) in graph.nodes.iter().zip(keeps) {
            if *keep {
                visible.add_node(n);
            } else {
                hidden.add_node(n);
            }
        }
        for (k, row) in &graph.metadata {
            if kept_metadata_ids.contains(k.as_str()) {
                visible.add_path(k);
            } else {
                hidden.add_path(k);
                hidden.add_path(&row.file_name);
            }
        }
        Self {
            longest_visible: visible.longest(),
            longest_hidden: hidden.longest().max(withheld.names.longest()),
            longest_folder: [&visible, &hidden, &withheld.names]
                .map(Names::longest_folder)
                .into_iter()
                .max()
                .unwrap_or(0),
            visible,
            hidden,
            withheld,
        }
    }

    /// Whether a page of the graph or a withheld one is in a folder with this slug.
    fn is_folder(&self, slug: &str) -> bool {
        let mut names = [&self.visible, &self.hidden, &self.withheld.names].into_iter();
        names.any(|names| names.folders.contains(slug))
    }

    /// Whether `key` is a removed page's name; `None` if it is nobody's. A name that a visible
    /// page shares is not hidden, but the short name of a visible page does not cover the full
    /// name of a removed one.
    fn hides(&self, key: &str) -> Option<bool> {
        [
            (&self.visible.full, false),
            (&self.hidden.full, true),
            (&self.withheld.names.full, true),
            (&self.visible.short, false),
            (&self.hidden.short, true),
            (&self.withheld.names.short, true),
        ]
        .into_iter()
        .find_map(|(names, hidden)| names.contains(key).then_some(hidden))
    }

    /// [`Self::hides`] for `key` in all its spellings, the written one first.
    fn hides_spelt(&self, key: &str) -> Option<bool> {
        self.hides(key)
            .or_else(|| self.hides(&page_links::same_blanks(key)))
            .or_else(|| slug_of(key).and_then(|slug| self.hides(&slug)))
    }

    /// Whether a value that names a page (a parent, a domain, a tag) names a removed one.
    fn is_hidden(&self, name: &str) -> bool {
        let bare = name.trim();
        match bare.strip_prefix("[[").and_then(|n| n.strip_suffix("]]")) {
            Some(link) => {
                self.leads_to_hidden(link.split('|').next().unwrap_or(link)) != Some(false)
            }
            // A link cut in two at its comma or `|`.
            None if bare.contains("[[") => {
                let link = bare.rsplit("[[").next().unwrap_or(bare);
                self.leads_to_hidden(link) != Some(false)
            }
            None => self.hides_spelt(&page_key(bare)) == Some(true),
        }
    }

    /// Whether a link to `target` leads to a removed page; `None` if that cannot be told. A path
    /// may start above the vault (`knowledge/Ns/Page`) or below it (`Page` beside its neighbour):
    /// its longest known end decides.
    fn leads_to_hidden(&self, target: &str) -> Option<bool> {
        let target = target.trim();
        let scheme = scheme_of(target);
        let into_vault = scheme
            .as_deref()
            .is_some_and(|scheme| page_links::VAULT_SCHEMES.contains(&scheme));
        if (scheme.is_some() && !into_vault) || has_host(target) {
            // Somewhere else, unless it is a page's own IRI or a page is called `Re:Plan`.
            if target.len() > page_links::MAX_TARGET {
                return Some(false);
            }
            let whole = page_links::decode(target).unwrap_or_else(|| target.to_string());
            let page = whole.split(['#', '^', '?']).next().unwrap_or(&whole);
            let names = [target, &whole, page].map(page_key);
            if names.iter().any(|key| self.hides(key) == Some(true)) {
                return Some(true);
            }
            let outside = whole.contains("//")
                || has_host(&whole)
                || scheme.is_some_and(|scheme| OUTSIDE_SCHEMES.contains(&scheme.as_str()));
            if outside {
                return Some(false);
            }
            let known = names.iter().find_map(|key| self.hides_spelt(key));
            return known.or(self.withheld.is_complete().then_some(false));
        }
        if target.len() > page_links::MAX_TARGET {
            return None;
        }
        let whole = page_links::decode(target)?;
        if into_vault {
            // Judged as it is written, part by part, and decoded: a page may have `&` or `=` in
            // its name.
            let parts = page_links::decode(target)
                .into_iter()
                .chain([target.to_string()])
                .flat_map(|address| address_parts(&address));
            let verdicts: Vec<Option<bool>> = parts
                .filter_map(|part| page_links::decode(&part))
                .map(|part| {
                    // The full stop after an address in a sentence.
                    let ended = part.trim_end_matches(['.', ',', ';', ':', '!']);
                    self.hides_spelt(&page_key(&part))
                        .or_else(|| self.hides_spelt(&page_key(ended)))
                })
                .collect();
            let hidden = verdicts.contains(&Some(true));
            let known = hidden || verdicts.contains(&Some(false)) || self.withheld.is_complete();
            return known.then_some(hidden);
        }
        let page = whole.split(['#', '^', '?']).next().unwrap_or(&whole);
        let key = page_key(page);
        let folders = path_ends(&key).count();
        // A page may have `#` or `?` in its name.
        if page.len() < whole.len()
            && path_ends(&page_key(&whole))
                .take(folders.min(MAX_FOLDERS))
                .any(|end| self.hides(end) == Some(true))
        {
            return Some(true);
        }
        let known = path_ends(&key)
            .take(MAX_FOLDERS)
            .find_map(|end| self.hides_spelt(end));
        // An image may be named after the page it belongs to.
        let image = [".png", ".jpg", ".jpeg", ".gif", ".svg", ".webp"]
            .iter()
            .find_map(|kind| key.strip_suffix(kind))
            .and_then(|name| path_ends(name).last())
            .and_then(|name| self.hides_spelt(name));
        known
            .or(image)
            // Without a complete record a page nobody knows may be a private one. No page at all
            // (`#heading`) is this one.
            .or(
                (folders == 0 || (folders <= MAX_FOLDERS && self.withheld.is_complete()))
                    .then_some(false),
            )
    }

    /// Take the links to removed pages out of a metadata row; whether there were any.
    fn scrub_row(&self, row: &mut Metadata) -> bool {
        // Topic keys are page names from the metadata store: keep only visible pages.
        let topics = row.topic_counts.len();
        row.topic_counts
            .retain(|k, _| self.visible.full.contains(&page_key(k)));
        let mut changed = row.topic_counts.len() != topics;
        for list in [&mut row.is_subclass_of, &mut row.belongs_to_domain] {
            let before = list.len();
            list.retain(|v| !self.is_hidden(v));
            changed |= list.len() != before;
            for value in list.iter_mut() {
                if let Some(cut) = self.cut_value(value) {
                    *value = cut;
                    changed = true;
                }
            }
            list.retain(|v| !v.is_empty());
        }
        if let Some(cut) = self.cut(&row.perplexity_link) {
            row.perplexity_link = cut;
            changed = true;
        }
        if let Some(cut) = row.definition.as_deref().and_then(|def| self.cut(def)) {
            row.definition = Some(cut);
            changed = true;
        }
        for text in row_words(row) {
            if let Some(cut) = text.as_deref().and_then(|text| self.cut_value(text)) {
                *text = Some(cut).filter(|cut| !cut.is_empty());
                changed = true;
            }
        }
        changed
    }

    /// Free text without the links to removed pages, the words of the link included (they are
    /// authored text about the hidden page), in every way a link can be written ([`page_links`]).
    /// Plain words are left alone, for the reason `domain` is (N3). A link to a page that does not
    /// exist stays, as written, exactly as a link to a page that is hidden would if it did not
    /// exist. A link that cannot be judged goes; without a complete record of the pages that are
    /// not published that is every link to a page nobody can see.
    fn scrub_links(&self, text: &str) -> String {
        if self.hidden.full.is_empty() && self.withheld.is_empty() {
            return text.to_string();
        }
        page_links::cut_links(text, &|target| self.leads_to_hidden(target))
    }

    /// [`Self::scrub_links`]; `None` if `text` stays as it is.
    fn cut(&self, text: &str) -> Option<String> {
        if !page_links::may_link(text) {
            return None;
        }
        Some(self.scrub_links(text)).filter(|cut| cut != text)
    }

    /// [`Self::cut`] for a value that may be a list or a map in JSON, whose texts are cut one by
    /// one: between its quotes and escapes a link would not be found. What is left empty goes.
    fn cut_value(&self, value: &str) -> Option<String> {
        if !page_links::may_link(value) {
            return None;
        }
        // A page can be called `2024` or `true`: a link to it is a list in JSON as well.
        let link = value.trim().strip_prefix("[[");
        let link = link.and_then(|rest| rest.strip_suffix("]]"));
        let link = link.is_some_and(|name| !name.contains(['[', ']', '{', '"', ',']));
        if !link && value.starts_with(['[', '{']) {
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(value) {
                let mut changed = false;
                let left = self.cut_json(json, &mut changed);
                return changed.then(|| left.map_or_else(String::new, |json| json.to_string()));
            }
        }
        self.cut(value).map(|cut| {
            // Of a list of links the commas are left.
            let rest = |c: char| c.is_whitespace() || c == ',';
            if cut.trim_matches(rest).is_empty() {
                String::new()
            } else {
                cut
            }
        })
    }

    fn cut_json(&self, json: serde_json::Value, changed: &mut bool) -> Option<serde_json::Value> {
        use serde_json::Value;
        let before = *changed;
        *changed = false;
        let left = match json {
            Value::String(text) => match self.cut(&text) {
                Some(cut) => {
                    *changed = true;
                    (!cut.trim().is_empty()).then_some(Value::String(cut))
                }
                None => Some(Value::String(text)),
            },
            Value::Array(items) => {
                let left: Vec<Value> = items
                    .into_iter()
                    .filter_map(|item| self.cut_json(item, changed))
                    .collect();
                (!*changed || !left.is_empty()).then_some(Value::Array(left))
            }
            Value::Object(map) => {
                let left: serde_json::Map<String, Value> = map
                    .into_iter()
                    .filter_map(|(key, value)| {
                        let key = match self.cut(&key) {
                            Some(cut) => {
                                *changed = true;
                                Some(cut).filter(|cut| !cut.trim().is_empty())?
                            }
                            None => key,
                        };
                        Some((key, self.cut_json(value, changed)?))
                    })
                    .collect();
                (!*changed || !left.is_empty()).then_some(Value::Object(left))
            }
            other => Some(other),
        };
        *changed |= before;
        left
    }

    /// What a visible node loses: the new value of each text that changes, `None` for one that
    /// goes. Every text it has is looked at, whatever its key ([`NOT_PAGE_TEXT`] apart), so a new
    /// one needs no line here. In the lists of page names, `is_subclass_of` (joined ",") and
    /// `tags` (joined ", "), a bare name counts as well. A plain word such as the `domain` of a page
    /// is left alone, because removing a value that merely shares a hidden page's name would
    /// itself reveal that page (N3).
    fn changes(&self, node: &Node) -> Vec<Change> {
        // No `..`: a new field of a node has to be put on one side or the other.
        let Node {
            label,
            group,
            metadata,
            user_data,
            id: _,
            metadata_id: _,
            owl_class_iri: _,
            node_type: _,
            color: _,
            data: _,
            x: _,
            y: _,
            z: _,
            vx: _,
            vy: _,
            vz: _,
            mass: _,
            file_size: _,
            size: _,
            weight: _,
        } = node;
        let kept = |cut: String| Some(cut).filter(|cut| !cut.is_empty());
        let mut changes = Vec::new();
        if let Some(cut) = self.cut_value(label) {
            // A page has a name: the leaf of its own identity, as for a page without a title.
            let own = || {
                let leaf = node.metadata_id.rsplit('/').next();
                leaf.unwrap_or(&node.metadata_id).to_string()
            };
            let title = kept(cut).unwrap_or_else(own);
            changes.push((TextField::Label, Some(title)));
            // Not the slug of what is left of the title: another page can have that one.
            let of_title = vault_core::slug::slugify(label);
            if metadata.get(SLUG_KEY) == Some(&of_title) {
                changes.push((TextField::Metadata(SLUG_KEY.into()), None));
            }
        }
        if let Some(cut) = group.as_deref().and_then(|group| self.cut_value(group)) {
            changes.push((TextField::Group, kept(cut)));
        }
        for (key, value) in metadata {
            let new = match key.as_str() {
                key if NOT_PAGE_TEXT.contains(&key) => None,
                // An empty one says that there was one.
                "definition" => self.cut(value).map(Some),
                "is_subclass_of" => self.cut_names(value, ",").map(kept),
                "tags" => self.cut_names(value, ", ").map(kept),
                _ => self.cut_value(value).map(kept),
            };
            if let Some(new) = new {
                changes.push((TextField::Metadata(key.clone()), new));
            }
        }
        for (key, value) in user_data.iter().flatten() {
            if let Some(cut) = self.cut_value(value) {
                changes.push((TextField::UserData(key.clone()), kept(cut)));
            }
        }
        changes
    }

    /// A list of page names without the hidden ones and without links to hidden pages.
    fn cut_names(&self, list: &str, sep: &str) -> Option<String> {
        let cut = self.cut_value(list);
        let now = cut.as_deref().unwrap_or(list);
        let values = || now.split(',').map(str::trim).filter(|v| !v.is_empty());
        let kept: Vec<&str> = values().filter(|v| !self.is_hidden(v)).collect();
        (cut.is_some() || kept.len() < values().count()).then(|| kept.join(sep))
    }
}

/// The metadata of a node that is no text of its page: what the server sets, and the page's own
/// place. A bracket in a file name is no link.
const NOT_PAGE_TEXT: [&str; 6] = [
    "type",
    PUBLIC_METADATA_KEY,
    OWNER_PUBKEY_METADATA_KEY,
    "source_file",
    "file_name",
    "file_token",
];

/// A text of a node, by where it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TextField {
    Label,
    Group,
    Metadata(String),
    UserData(String),
}

/// The new value of a text, `None` if it goes.
type Change = (TextField, Option<String>);

fn apply(node: &mut Node, changes: &[Change]) {
    for (field, value) in changes {
        let (map, key) = match field {
            TextField::Label => {
                node.label = value.clone().unwrap_or_default();
                continue;
            }
            TextField::Group => {
                node.group = value.clone();
                continue;
            }
            TextField::Metadata(key) => (Some(&mut node.metadata), key),
            TextField::UserData(key) => (node.user_data.as_mut(), key),
        };
        let Some(map) = map else { continue };
        match value {
            Some(value) => map.insert(key.clone(), value.clone()),
            None => map.remove(key),
        };
    }
}

/// How many texts of a metadata row have no rule of their own.
const ROW_WORDS: usize = 8;

/// The texts of a metadata row that have no rule of their own.
fn row_words(row: &mut Metadata) -> [&mut Option<String>; ROW_WORDS] {
    // No `..`: a new field of a row has to be put on one side or the other.
    let Metadata {
        term_id,
        preferred_term,
        source_domain,
        ontology_status,
        owl_class,
        owl_physicality,
        owl_role,
        maturity,
        // With a rule of their own in `scrub_row`.
        definition: _,
        perplexity_link: _,
        topic_counts: _,
        belongs_to_domain: _,
        is_subclass_of: _,
        // No text of the page.
        file_name: _,
        file_size: _,
        node_size: _,
        hyperlink_count: _,
        sha1: _,
        node_id: _,
        last_modified: _,
        last_content_change: _,
        last_commit: _,
        change_count: _,
        file_blob_sha: _,
        last_perplexity_process: _,
        quality_score: _,
        authority_score: _,
    } = row;
    [
        term_id,
        preferred_term,
        source_domain,
        ontology_status,
        owl_class,
        owl_physicality,
        owl_role,
        maturity,
    ]
}

/// [`row_words`] and the two single texts with a rule of their own: what [`fingerprint`] reads.
fn row_texts(row: &Metadata) -> [Option<&String>; ROW_WORDS + 2] {
    [
        Some(&row.perplexity_link),
        row.definition.as_ref(),
        row.term_id.as_ref(),
        row.preferred_term.as_ref(),
        row.source_domain.as_ref(),
        row.ontology_status.as_ref(),
        row.owl_class.as_ref(),
        row.owl_physicality.as_ref(),
        row.owl_role.as_ref(),
        row.maturity.as_ref(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The drop set applied to `(id, payload)` pairs, as every wire path applies it (the
    /// production paths filter inline; this helper only lets the tests state the result).
    fn apply_drop_set<T>(nodes: &mut Vec<(u32, T)>, drop_set: &HashSet<u32>) -> usize {
        let before = nodes.len();
        nodes.retain(|(id, _)| !drop_set.contains(id));
        before - nodes.len()
    }

    // A stand-in for the encoder payload; the filter is generic over the data half.
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Payload(u32);

    fn pairs() -> Vec<(u32, Payload)> {
        vec![
            (10, Payload(10)), // public
            (11, Payload(11)), // private, owned by "alice"
            (12, Payload(12)), // private, owned by "bob"
            (13, Payload(13)), // private, unknown owner
        ]
    }

    fn meta() -> Vec<NodeVisibility> {
        vec![
            NodeVisibility::public(10),
            NodeVisibility::private_owned_by(11, "alice"),
            NodeVisibility::private_owned_by(12, "bob"),
            NodeVisibility::private_unowned(13),
        ]
    }

    #[test]
    fn empty_drop_set_is_passthrough_untouched() {
        // Simulates the flag-OFF path: no drop set is ever computed, so the
        // encoder input must be byte-for-byte identical.
        let mut nodes = pairs();
        let original = nodes.clone();
        let empty: HashSet<u32> = HashSet::new();
        let dropped = apply_drop_set(&mut nodes, &empty);
        assert_eq!(dropped, 0);
        assert_eq!(nodes, original, "empty drop set must not mutate the vec");
    }

    #[test]
    fn flag_on_drops_private_ids_for_non_owner() {
        // Caller "alice" keeps public (10) + her own private (11); bob's (12)
        // and the unknown-owner (13) private nodes drop.
        let drop = compute_private_opaque_ids(&meta(), Some("alice"));
        assert_eq!(drop, HashSet::from([12, 13]));

        let mut nodes = pairs();
        let dropped = apply_drop_set(&mut nodes, &drop);
        assert_eq!(dropped, 2);
        let kept: Vec<u32> = nodes.iter().map(|(id, _)| *id).collect();
        assert_eq!(
            kept,
            vec![10, 11],
            "non-owner private nodes must be dropped"
        );
    }

    #[test]
    fn owner_sees_own_private_nodes() {
        // "bob" keeps public (10) + his own private (12); alice's (11) and the
        // unknown-owner (13) drop.
        let drop = compute_private_opaque_ids(&meta(), Some("bob"));
        assert_eq!(drop, HashSet::from([11, 13]));

        let mut nodes = pairs();
        apply_drop_set(&mut nodes, &drop);
        let kept: Vec<u32> = nodes.iter().map(|(id, _)| *id).collect();
        assert_eq!(kept, vec![10, 12], "owner must still see their own nodes");
    }

    #[test]
    fn anonymous_caller_is_fail_closed_public_only() {
        // No session pubkey ⇒ every private node drops regardless of owner.
        let drop = compute_private_opaque_ids(&meta(), None);
        assert_eq!(drop, HashSet::from([11, 12, 13]));

        let mut nodes = pairs();
        apply_drop_set(&mut nodes, &drop);
        let kept: Vec<u32> = nodes.iter().map(|(id, _)| *id).collect();
        assert_eq!(kept, vec![10], "anonymous callers get a public-only graph");
    }

    #[test]
    fn all_public_yields_empty_drop_set() {
        let all_public = vec![
            NodeVisibility::public(1),
            NodeVisibility::public(2),
            NodeVisibility::public(3),
        ];
        assert!(compute_private_opaque_ids(&all_public, None).is_empty());
        assert!(compute_private_opaque_ids(&all_public, Some("anyone")).is_empty());
    }

    #[test]
    fn drop_set_ids_absent_from_pairs_are_ignored() {
        // A drop set carrying ids not present in the frame removes nothing extra.
        let mut nodes = pairs();
        let drop = HashSet::from([99, 100]);
        let dropped = apply_drop_set(&mut nodes, &drop);
        assert_eq!(dropped, 0);
        assert_eq!(nodes.len(), 4);
    }

    // ---- ADR-2003: the three caller classes, over one corpus ---------------

    const OWNER: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    /// One corpus exercising every visibility shape at once:
    /// 1 public, 2 private-owned-by-OWNER, 3 private-owned-by-OTHER,
    /// 4 private with an unknown owner.
    fn corpus() -> Vec<NodeVisibility> {
        vec![
            NodeVisibility::public(1),
            NodeVisibility::private_owned_by(2, OWNER),
            NodeVisibility::private_owned_by(3, OTHER),
            NodeVisibility::private_unowned(4),
        ]
    }

    fn kept_for(session: Option<&str>) -> Vec<u32> {
        let drop = compute_private_opaque_ids(&corpus(), session);
        let mut kept: Vec<u32> = corpus()
            .iter()
            .map(|n| n.wire_id)
            .filter(|id| !drop.contains(id))
            .collect();
        kept.sort_unstable();
        kept
    }

    /// An anonymous caller sees the public-only graph. Every private node
    /// drops, whether or not its owner is known — the fail-closed rule.
    #[test]
    fn anonymous_caller_sees_only_public_nodes() {
        assert_eq!(kept_for(None), vec![1]);
    }

    /// An owner sees the public graph plus their own private nodes, and nobody
    /// else's.
    #[test]
    fn owner_sees_public_plus_their_own_private_nodes() {
        assert_eq!(kept_for(Some(OWNER)), vec![1, 2]);
    }

    /// A different authenticated caller sees the public graph plus *their* own
    /// private nodes — here, none.
    #[test]
    fn non_owner_sees_public_plus_only_their_own() {
        assert_eq!(kept_for(Some(OTHER)), vec![1, 3]);
    }

    /// A private node whose owner is unknown is never visible to anyone. It is
    /// not "owned by the caller" for any caller, so it fails closed.
    #[test]
    fn an_unowned_private_node_is_invisible_to_every_caller() {
        for session in [None, Some(OWNER), Some(OTHER)] {
            assert!(
                !kept_for(session).contains(&4),
                "an unowned private node must never reach the wire"
            );
        }
    }

    /// The union of what every caller can see never exceeds the corpus, and no
    /// caller sees another's private node. Stated as an invariant over the
    /// three caller classes rather than three separate assertions.
    #[test]
    fn no_caller_ever_sees_another_callers_private_node() {
        let owner_view = kept_for(Some(OWNER));
        let other_view = kept_for(Some(OTHER));
        assert!(!owner_view.contains(&3), "OWNER must not see OTHER's node");
        assert!(!other_view.contains(&2), "OTHER must not see OWNER's node");
    }

    /// A public-to-private transition: the same node id, re-published as
    /// private, disappears for every caller but its owner. This is the
    /// visibility-change case the ADR names — the filter is evaluated per
    /// snapshot, so a re-published corpus takes effect immediately.
    #[test]
    fn a_public_to_private_transition_takes_effect_on_the_next_snapshot() {
        let before = vec![NodeVisibility::public(7)];
        for session in [None, Some(OWNER), Some(OTHER)] {
            assert!(compute_private_opaque_ids(&before, session).is_empty());
        }

        let after = vec![NodeVisibility::private_owned_by(7, OWNER)];
        assert!(compute_private_opaque_ids(&after, None).contains(&7));
        assert!(compute_private_opaque_ids(&after, Some(OTHER)).contains(&7));
        assert!(
            !compute_private_opaque_ids(&after, Some(OWNER)).contains(&7),
            "the owner keeps seeing their own node"
        );
    }

    /// An owner change hands visibility to the new owner and takes it from the
    /// old one, with no stale retention in the filter itself.
    #[test]
    fn an_owner_change_moves_visibility() {
        let before = vec![NodeVisibility::private_owned_by(8, OWNER)];
        assert!(!compute_private_opaque_ids(&before, Some(OWNER)).contains(&8));
        assert!(compute_private_opaque_ids(&before, Some(OTHER)).contains(&8));

        let after = vec![NodeVisibility::private_owned_by(8, OTHER)];
        assert!(
            compute_private_opaque_ids(&after, Some(OWNER)).contains(&8),
            "the previous owner loses visibility"
        );
        assert!(!compute_private_opaque_ids(&after, Some(OTHER)).contains(&8));
    }

    /// Re-authenticating as a different pubkey changes what the same connection
    /// may see: the filter holds no per-connection state, so the drop set is a
    /// pure function of (corpus, session pubkey).
    #[test]
    fn reauthentication_changes_the_drop_set_with_no_retained_state() {
        let nodes = corpus();
        let anon = compute_private_opaque_ids(&nodes, None);
        let as_owner = compute_private_opaque_ids(&nodes, Some(OWNER));
        let back_to_anon = compute_private_opaque_ids(&nodes, None);

        assert_ne!(anon, as_owner);
        assert_eq!(
            anon, back_to_anon,
            "dropping the session must restore the anonymous view exactly"
        );
    }

    /// Edge visibility: an edge survives only when BOTH endpoints survive. This
    /// is the rule the socket path applies to initial edges, asserted here over
    /// the same drop set so the two cannot diverge.
    #[test]
    fn an_edge_survives_only_when_both_endpoints_do() {
        let drop = compute_private_opaque_ids(&corpus(), Some(OWNER));
        let edges = [(1u32, 2u32), (1, 3), (2, 3), (1, 4), (2, 2)];
        let kept: Vec<(u32, u32)> = edges
            .into_iter()
            .filter(|(s, t)| !drop.contains(s) && !drop.contains(t))
            .collect();
        assert_eq!(
            kept,
            vec![(1, 2), (2, 2)],
            "only edges between nodes the owner can see survive"
        );
    }

    /// An empty drop set leaves the payload untouched and allocates nothing —
    /// the flag-off hot path.
    #[test]
    fn an_empty_drop_set_is_a_no_op() {
        let mut pairs = vec![(1u32, Payload(10)), (2, Payload(20))];
        let before = pairs.clone();
        assert_eq!(apply_drop_set(&mut pairs, &HashSet::new()), 0);
        assert_eq!(pairs, before);
    }

    /// The drop set applies identically to any payload type, which is what lets
    /// the same set filter node positions, agent nodes and labels.
    #[test]
    fn the_drop_set_applies_to_any_payload_type() {
        let drop = compute_private_opaque_ids(&corpus(), None);

        let mut positions = vec![(1u32, [0.0f32; 3]), (2, [1.0; 3]), (3, [2.0; 3])];
        assert_eq!(apply_drop_set(&mut positions, &drop), 2);
        assert_eq!(positions.len(), 1);

        let mut labels = vec![
            (1u32, "public".to_string()),
            (2, "owner private".to_string()),
            (4, "unowned private".to_string()),
        ];
        assert_eq!(apply_drop_set(&mut labels, &drop), 2);
        assert_eq!(labels, vec![(1, "public".to_string())]);
    }
}

/// The views with a complete record in which no page is withheld.
#[cfg(test)]
fn view(graph: &Arc<GraphData>, pubkey: Option<&str>, filter_on: bool) -> Arc<GraphData> {
    view_with(graph, pubkey, filter_on, WithheldNames::complete([]))
}

#[cfg(test)]
fn view_with(
    graph: &Arc<GraphData>,
    pubkey: Option<&str>,
    filter_on: bool,
    withheld: WithheldNames,
) -> Arc<GraphData> {
    if !filter_on {
        return Arc::clone(graph);
    }
    subgraph_without(graph, |n| node_is_visible(n, pubkey), Arc::new(withheld))
}

#[cfg(test)]
mod subgraph_tests {
    use super::*;
    use crate::models::edge::Edge;
    use crate::models::metadata::Metadata;

    const OWNER: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn node(id: u32, metadata_id: &str, meta: &[(&str, &str)]) -> Node {
        let mut n = Node::new_with_id(metadata_id.to_string(), Some(id));
        for (k, v) in meta {
            n.metadata.insert((*k).to_string(), (*v).to_string());
        }
        n
    }

    /// 1 public, 2 private owned by OWNER, 3 private with an unknown owner, plus a metadata row
    /// (`orphan.md`) that no node names.
    fn graph() -> Arc<GraphData> {
        let mut g = GraphData::new();
        g.nodes = vec![
            node(1, "public.md", &[("public", "TRUE")]),
            node(2, "owned.md", &[("owner_pubkey", OWNER)]),
            node(3, "unowned.md", &[]),
        ];
        g.edges = vec![
            Edge::new(1, 2, 1.0),
            Edge::new(1, 3, 1.0),
            Edge::new(2, 2, 1.0),
        ];
        for id in ["public.md", "owned.md", "unowned.md", "orphan.md"] {
            g.metadata.insert(id.to_string(), Metadata::default());
            g.id_to_metadata.insert(format!("k-{id}"), id.to_string());
        }
        Arc::new(g)
    }

    fn ids(g: &GraphData) -> Vec<u32> {
        g.nodes.iter().map(|n| n.id).collect()
    }

    fn edges(g: &GraphData) -> Vec<(u32, u32)> {
        g.edges.iter().map(|e| (e.source, e.target)).collect()
    }

    fn metadata_keys(g: &GraphData) -> Vec<String> {
        let mut k: Vec<String> = g.metadata.keys().cloned().collect();
        k.sort();
        k
    }

    #[test]
    fn anonymous_caller_gets_the_public_subgraph_and_its_metadata_only() {
        let v = view(&graph(), None, true);
        assert_eq!(ids(&v), vec![1]);
        assert!(edges(&v).is_empty(), "edges touching dropped nodes go");
        assert_eq!(metadata_keys(&v), vec!["public.md".to_string()]);
        assert_eq!(v.id_to_metadata.len(), 1);
    }

    #[test]
    fn a_non_owner_sees_what_an_anonymous_caller_sees() {
        let v = view(&graph(), Some(OTHER), true);
        assert_eq!(ids(&v), vec![1]);
        assert_eq!(metadata_keys(&v), vec!["public.md".to_string()]);
    }

    #[test]
    fn the_owner_also_sees_their_private_node_and_its_edges() {
        let v = view(&graph(), Some(OWNER), true);
        assert_eq!(ids(&v), vec![1, 2]);
        assert_eq!(edges(&v), vec![(1, 2), (2, 2)]);
        assert_eq!(
            metadata_keys(&v),
            vec!["owned.md".to_string(), "public.md".to_string()]
        );
    }

    #[test]
    fn an_orphan_metadata_row_fails_closed_even_when_no_node_drops() {
        let mut g = GraphData::new();
        g.nodes = vec![node(1, "public.md", &[("public", "true")])];
        g.metadata
            .insert("public.md".to_string(), Metadata::default());
        g.metadata
            .insert("orphan.md".to_string(), Metadata::default());
        let v = view(&Arc::new(g), None, true);
        assert_eq!(metadata_keys(&v), vec!["public.md".to_string()]);
    }

    #[test]
    fn nothing_to_remove_returns_the_same_allocation() {
        let mut g = GraphData::new();
        g.nodes = vec![node(1, "public.md", &[("public", "true")])];
        g.metadata
            .insert("public.md".to_string(), Metadata::default());
        let g = Arc::new(g);
        assert!(Arc::ptr_eq(&view(&g, None, true), &g));
    }

    #[test]
    fn filter_off_is_the_explicit_opt_out_and_passes_everything() {
        let g = graph();
        assert!(Arc::ptr_eq(&view(&g, None, false), &g));
    }

    #[test]
    fn a_public_node_ignores_its_owner_key() {
        let n = node(9, "p.md", &[("public", "true"), ("owner_pubkey", OWNER)]);
        assert!(node_is_visible(&n, None));
        assert_eq!(NodeVisibility::of_node(&n), NodeVisibility::public(9));
    }

    #[test]
    fn of_node_agrees_with_the_drop_set_rule() {
        let g = graph();
        let projected: Vec<NodeVisibility> = g.nodes.iter().map(NodeVisibility::of_node).collect();
        for caller in [None, Some(OWNER), Some(OTHER)] {
            let drop = compute_private_opaque_ids(&projected, caller);
            for n in &g.nodes {
                assert_eq!(node_is_visible(n, caller), !drop.contains(&n.id));
            }
        }
    }

    /// ADR-060 M1: a visible page that links to, subclasses or sits in a hidden page must not
    /// carry the hidden page's name. `topic_counts` keys are page names, so they are kept only
    /// when they name a visible page; the page-reference fields (`is_subclass_of`,
    /// `belongs_to_domain`, `tags`) drop only names of removed pages; plain text such as `domain`
    /// is never touched (N2, N3).
    #[test]
    fn hidden_page_names_are_scrubbed_from_visible_rows_and_nodes() {
        let mut g = (*graph()).clone();
        g.nodes[0].label = "Public".into();
        g.nodes[1].label = "Owned".into();
        g.nodes[2].label = "Unowned Secret".into();
        g.nodes[0]
            .metadata
            .insert("is_subclass_of".into(), "Thing,Unowned Secret".into());
        g.nodes[0]
            .metadata
            .insert("domain".into(), "unowned".into());
        g.nodes[0]
            .metadata
            .insert("source_domain".into(), "ai".into());
        // `#tag` / `tags::` values are page references (N2), joined ", " by the parser.
        g.nodes[0]
            .metadata
            .insert("tags".into(), "unowned, Unowned Secret, public".into());
        let row = g.metadata.get_mut("public.md").unwrap();
        row.topic_counts = [("unowned".to_string(), 2), ("public".to_string(), 1)]
            .into_iter()
            .collect();
        row.is_subclass_of = vec!["Thing".into(), "unowned".into()];
        row.belongs_to_domain = vec!["Unowned Secret".into(), "ai".into()];
        let g = Arc::new(g);

        let out = view(&g, None, true);
        let row = &out.metadata["public.md"];
        let topics: Vec<&String> = row.topic_counts.keys().collect();
        assert_eq!(
            topics,
            vec!["public"],
            "a hidden page name must not survive as a topic"
        );
        assert_eq!(row.is_subclass_of, vec!["Thing".to_string()]);
        assert_eq!(row.belongs_to_domain, vec!["ai".to_string()]);
        let n = &out.nodes[0].metadata;
        assert_eq!(n.get("is_subclass_of").map(String::as_str), Some("Thing"));
        // N3: `domain` is plain frontmatter text, not a page reference. Dropping it because a
        // hidden page shares the name would itself reveal that page.
        assert_eq!(
            n.get("domain").map(String::as_str),
            Some("unowned"),
            "a plain domain value must not vanish because a hidden page shares its name"
        );
        assert_eq!(
            n.get("tags").map(String::as_str),
            Some("public"),
            "a tag naming a hidden page is a page reference and is scrubbed"
        );
        assert_eq!(n.get("source_domain").map(String::as_str), Some("ai"));

        // The owner sees their own page named; the unowned one is still scrubbed.
        let owner = view(&g, Some(OWNER), true);
        assert!(!owner.metadata["public.md"]
            .topic_counts
            .contains_key("unowned"));
    }
}

#[cfg(test)]
mod definition_scrub_tests {
    use super::*;
    use crate::models::metadata::Metadata;
    use crate::models::node::Node;

    /// A visible page whose authored definition links a hidden page, and (when `with_hidden`)
    /// the hidden page itself. Without it, the same definition links a page that does not
    /// exist, which is left alone.
    fn graph(with_hidden: bool) -> Arc<GraphData> {
        let mut g = GraphData::default();
        let mut public = Node::new_with_id("Public.md".to_string(), None);
        public.id = 1;
        public.label = "Public".into();
        public.metadata.insert("public".into(), "true".into());
        public.metadata.insert(
            "definition".into(),
            "Built on [[Secret Plan]], [[Secret Plan|the plan]], [[Secret Plan#Goals]] and \
             ![[Secret Plan]], see [[Public]]. Also [the plan](Secret Plan), \
             [goals](Secret Plan.md#Goals), [us](Public) and [web](https://example.org/Secret Plan)."
                .into(),
        );
        g.nodes.push(public);
        g.metadata.insert(
            "Public.md".into(),
            Metadata {
                file_name: "Public.md".into(),
                definition: Some("Built on [[Secret Plan]], see [[Public]].".into()),
                ..Metadata::default()
            },
        );
        if with_hidden {
            let mut hidden = Node::new_with_id("Secret Plan.md".to_string(), None);
            hidden.id = 2;
            hidden.label = "Secret Plan".into();
            g.nodes.push(hidden);
            g.metadata.insert(
                "Secret Plan.md".into(),
                Metadata {
                    file_name: "Secret Plan.md".into(),
                    ..Metadata::default()
                },
            );
        }
        Arc::new(g)
    }

    /// Review VC-19 Open: `scrub_row` left free-text `definition` alone, so an authored
    /// definition that links a hidden page named it to every caller.
    #[test]
    fn a_definition_never_names_a_hidden_page() {
        let out = view(&graph(true), None, true);
        let row = out.metadata["Public.md"].definition.clone().unwrap();
        let node = out.nodes[0].metadata["definition"].clone();
        assert!(!row.contains("Secret"), "row definition: {row}");
        // The node definition keeps one deliberate "Secret": the external URL text, which is
        // not a page reference. No link syntax may still name the page.
        assert!(!node.contains("[[Secret"), "node wikilink: {node}");
        assert!(!node.contains("](Secret"), "node md link: {node}");
        assert!(
            !node.contains("Goals") && !node.contains('!'),
            "node definition: {node}"
        );
        assert!(row.contains("[[Public]]"), "a visible link survives: {row}");
        // Markdown links: a hidden target is cut whether bare, `.md`-suffixed or anchored; a
        // visible target and an external URL survive, even when the URL text names the page.
        assert!(
            node.contains("[us](Public)"),
            "visible md link survives: {node}"
        );
        assert!(
            node.contains("[web](https://example.org/Secret Plan)"),
            "an external URL is not a page reference: {node}"
        );
        assert!(
            !node.contains("[the plan]") && !node.contains("[goals]"),
            "md links to the hidden page are cut: {node}"
        );
    }

    /// The definition of a visible page after the page `Ns/Gone Leaf`, titled "The Lost Title",
    /// was removed; `also` are other visible pages as (identity, title).
    fn scrubbed(definition: &str, also: &[(&str, &str)]) -> String {
        let page = |id: u32, identity: &str, title: &str, public: bool| {
            let mut n = Node::new_with_id(identity.to_string(), None);
            n.id = id;
            n.label = title.into();
            n.metadata
                .insert("source_file".into(), format!("{identity}.md"));
            if public {
                n.metadata.insert("public".into(), "true".into());
            }
            n
        };
        let mut stays = page(1, "Ns/Stays", "Stays", true);
        stays
            .metadata
            .insert("definition".into(), definition.to_string());
        let mut gone = page(2, "Ns/Gone Leaf", "The Lost Title", false);
        gone.metadata
            .insert("slug".into(), "authored-slug".to_string());
        gone.metadata
            .insert(ALIASES_KEY.into(), r#"["Second, Name"]"#.to_string());
        let mut g = GraphData {
            nodes: vec![stays, gone],
            ..GraphData::default()
        };
        for (i, (identity, title)) in also.iter().enumerate() {
            g.nodes.push(page(10 + i as u32, identity, title, true));
        }
        view(&Arc::new(g), None, true).nodes[0].metadata["definition"].clone()
    }

    /// Every spelling of a target that leads to the page.
    const TARGETS: &[&str] = &[
        "Gone Leaf",
        "gone leaf.md",
        "GONE LEAF.MD",
        "Gone_Leaf",
        "gone-leaf",
        "The Lost Title",
        "the-lost-title",
        "authored-slug",
        "second, name",
        "Ns/Gone Leaf",
        "ns___gone leaf",
        "Ns\\Gone Leaf",
        "ns-gone-leaf",
        "knowledge/Ns/Gone Leaf.md",
        "./Gone Leaf.md",
        "../Ns/Gone Leaf.md",
        "/Ns/Gone Leaf",
        "Gone%20Leaf",
        "Gone%20Leaf.md",
        "Gone%2520Leaf.md",
        "Gone%252520Leaf.md",
        "Ns%2FGone%20Leaf",
        "%47one%20Leaf%2Emd",
        "Gone&#32;Leaf",
        "Gone&nbsp;Leaf",
        "&#x47;one Leaf",
        "Gone Leaf#Part",
        "Gone%20Leaf.md#Part",
        "Gone%20Leaf%23Part",
        "Gone%20Leaf.md?raw=1#Part",
        "Gone Leaf^block",
        "Gone\u{a0}Leaf",
        "Gone\u{200b} Leaf",
        // Nobody can tell what these are.
        "Caf%E9",
        "Gone&mystery;Leaf",
        "%25252525252525252525",
    ];

    #[test]
    fn a_removed_page_is_not_named_by_any_link() {
        for target in TARGETS {
            let links = [
                format!("[[{target}]]"),
                format!("[[{target}|shown]]"),
                format!("[[{target}\\|shown]]"),
                format!("[[{target}|the [big] one]]"),
                format!("![[{target}]]"),
                format!("![[{target}|200]]"),
                format!("[shown]({target})"),
                format!("[shown](<{target}>)"),
                format!("[shown]( {target} \"The (old) one)\" )"),
                format!("[shown]({target} 'Gone Leaf')"),
                format!("![shown]({target})"),
                format!("[shown [again]]({target})"),
                format!("[shown \\] again \\[]({target})"),
                format!("[![shown](https://example.org/a.png)]({target})"),
                format!("[[1]]({target})"),
                format!("<a href=\"{target}\">shown <b>it</b></a>"),
                format!("<A class=x HREF='{target}'>shown</A >"),
                format!("<img alt=\"\" src=\"{target}\"/>"),
            ];
            for link in links {
                let text = format!("Before {link} after [[Stays]].");
                let left = scrubbed(&text, &[]);
                assert_eq!(left, "Before  after [[Stays]].", "{link}");
            }
            // Its definition, alone and with a title, in one line with other text.
            let encoded = target.replace(' ', "%20");
            for definition in [
                format!("[ref]: {encoded}"),
                format!("[ref]: <{target}> \"Gone Leaf\""),
                format!("[ref]:   {encoded} 'Gone Leaf'"),
            ] {
                let text = format!("See [it][ref], [it] [Ref][] and [ref]. {definition}");
                assert_eq!(scrubbed(&text, &[]), "See , [it]  and . ", "{definition}");
            }
        }
        for (text, left) in [
            ("<Gone%20Leaf.md> <Gone Leaf> </b>", "  </b>"),
            ("[Gone Leaf][], [Gone Leaf], [ ] [x]", ", , [ ] [x]"),
            ("[[ [[Gone Leaf]].", "[[ ."),
            ("\\[shown](Gone%20Leaf.md).", "\\[shown."),
            ("a word [[Stays]][Gone Leaf] b", "a word [[Stays]] b"),
            // No link, but it names the page.
            ("a [it][gone leaf] b [Gone Leaf][1] c", "a  b  c"),
            ("a obsidian://open?vault=v&file=Gone%20Leaf, b", "a  b"),
            ("a <OBSIDIAN://vault/v/Ns/Gone%20Leaf> b", "a  b"),
            ("a ![plot](img/Gone%20Leaf.png) b", "a  b"),
            ("a <span data-path=\"Gone Leaf.md\">b", "a b"),
            // No end.
            ("a [shown](Gone%20Leaf.md", "a "),
            ("a [shown](<Gone Leaf.md and\nmore", "a \nmore"),
            ("a [shown](Gone Leaf.md and more", "a "),
            ("a <a href=\"Gone Leaf.md", "a "),
            ("a <a href=\"Gone Leaf.md\">shown", "a "),
            // Into the vault by another way.
            ("[a](obsidian://open?vault=v&file=Ns%2FGone%20Leaf) b", " b"),
            ("[a](file:///vault/Ns/Gone%20Leaf.md) b", " b"),
        ] {
            assert_eq!(scrubbed(text, &[]), left, "{text}");
        }
    }

    #[test]
    fn composed_and_decomposed_letters_are_the_same() {
        let mut g = (*graph(true)).clone();
        g.nodes[1].metadata_id = "Cafe\u{301} Zu\u{308}rich".into();
        g.nodes[1].label = "Caf\u{e9} Z\u{fc}rich".into();
        g.nodes[0].metadata.insert(
            "definition".into(),
            "[[caf\u{e9} z\u{fc}rich]][a](Cafe%CC%81%20Zu%CC%88rich.md)[a](CAF%C3%89_Z%C3%9CRICH)[[Caf]]"
                .into(),
        );
        let out = view(&Arc::new(g), None, true);
        assert_eq!(out.nodes[0].metadata["definition"], "[[Caf]]");
    }

    #[test]
    fn other_links_stay_as_they_are_written() {
        for text in [
            "[[Stays]], [[ns/stays|it]], [it](Stays.md), [it](../Ns/Stays.md), ![[Stays#A|b]]",
            "[[Nobody]], [[Leaf]], [[Gone]], [[#Gone Leaf]], [n](Nobody%20(2).md \"Gone\")",
            "[web](https://example.org/Gone%20Leaf), <https://example.org/a?b=c>, [m](mailto:a@b)",
            "gone leaf, 100% [x] (y), a < b && c > d, [^1], [^1]: note, [sic], \\[ \\] \\",
            "<a href=\"Stays.md\">it</a> <b class=\"gone-leaf\">x</b> <!-- c --> <br/>",
            "[it][s], [s][], [s], [S]: Stays.md \"Title\" and [[it]](Stays.md), ]( [ ]] [[",
            "m[i][j] = 0, see [the paper][12] and [1][2], [it][elsewhere], [it][^1], w[gone-leaf]",
            "m[gone-leaf][gone-leaf] = m[0][gone-leaf], Vec<Gone> and Vec<gone-leaf>, <p data-kind=\"gone-leaf\" title='Gone Leaf'>t</p>",
            "[x](www.example.com/gone-leaf) [x](//example.com/gone-leaf) [x](doi:10.1/gone-leaf)",
            "[x](ftp://example.com/gone-leaf/a.txt) [x](zotero://select/gone-leaf) files/gone-leaf",
            "obsidian://open?vault=v&file=Stays, [x](files/gone-leaf.pdf) file:///etc/hosts",
            "![](data:image/png;base64,AAAA) caf\u{e9} \u{1f600} [\u{1f600}](Nobody)",
        ] {
            assert_eq!(scrubbed(text, &[]), text);
        }
    }

    /// A reader waits for this, so the time must grow with the text and not with its square.
    #[test]
    fn hostile_text_takes_time_in_proportion_to_its_length() {
        for part in [
            "[",
            "]",
            "[[",
            "]]",
            "](",
            "[](",
            "[a](",
            "[[a",
            "![[",
            "<a ",
            "<a href=\"",
            "<",
            "\\",
            "]:",
            "[a]:",
            "[a]:<",
            "](<",
            "[a]:a%20b",
            "][",
            "[a][",
            "[a](b",
            "]( \"",
            "[[]]",
            "[]",
            "%25",
            "a/",
            "&amp;",
            "<b \"",
            "obsidian://",
            "file:",
            "a://",
            "[a][b]",
        ] {
            for shape in 0..3 {
                let size = 100_000;
                let run = part.repeat(size / part.len());
                let text = match shape {
                    0 => run,
                    1 => format!("[a]({run})"),
                    _ => format!("{}{}", run, ")]]>".repeat(size / 4)),
                };
                let start = std::time::Instant::now();
                scrubbed(&text, &[]);
                let took = start.elapsed();
                println!("{:>8} us  {part} {shape}", took.as_micros());
                assert!(took.as_secs() < 5, "{part} {shape}: {took:?}");
            }
        }
    }

    #[test]
    fn a_name_shared_with_a_visible_page_stays() {
        // The visible page has the same file name in another folder.
        let twin = [("Other/Gone Leaf", "Twin")];
        assert_eq!(scrubbed("[[Gone Leaf]]", &twin), "[[Gone Leaf]]");
        assert_eq!(
            scrubbed("[[Other/Gone Leaf]]", &twin),
            "[[Other/Gone Leaf]]"
        );
        assert_eq!(scrubbed("[[Ns/Gone Leaf]]", &twin), "");
        // A file name does not cover a removed page's title.
        let leaf = [("Other/The Lost Title", "Twin")];
        assert_eq!(scrubbed("[[The Lost Title]]", &leaf), "");
    }

    #[test]
    fn a_link_to_a_page_that_does_not_exist_is_left_as_written() {
        // Nothing hidden, so the input is returned unchanged.
        let g = graph(false);
        let out = view(&g, None, true);
        assert!(out.metadata["Public.md"]
            .definition
            .as_deref()
            .unwrap()
            .contains("[[Secret Plan]]"));
    }
}

#[cfg(test)]
mod withheld_tests {
    use super::*;
    use crate::utils::withheld_names::WithheldPage;

    fn only_page(definition: &str) -> Arc<GraphData> {
        let mut node = Node::new_with_id("Ns/Stays".into(), None);
        node.id = 1;
        node.label = "Stays".into();
        node.metadata.insert("public".into(), "true".into());
        node.metadata
            .insert("definition".into(), definition.to_string());
        Arc::new(GraphData {
            nodes: vec![node],
            ..GraphData::default()
        })
    }

    fn note() -> WithheldPage {
        WithheldPage {
            path: "working/Diary/My Plan.md".into(),
            identity: Some("Diary/My Plan".into()),
            title: Some("What I want".into()),
            aliases: vec!["Second, Name".into()],
            ..WithheldPage::default()
        }
    }

    fn read(definition: &str, withheld: WithheldNames) -> String {
        let out = view_with(&only_page(definition), None, true, withheld);
        out.nodes[0].metadata["definition"].clone()
    }

    #[test]
    fn a_note_that_is_not_in_the_graph_is_not_named_by_any_link() {
        for target in [
            "My Plan",
            "my-plan",
            "my_plan.md",
            "Diary/My Plan",
            "working/Diary/My Plan.md",
            "../working/Diary/My%20Plan.md",
            "What I want",
            "what-i-want",
            "Second, Name",
            "My%2520Plan",
            "My&#32;Plan",
        ] {
            for link in [
                format!("[[{target}]]"),
                format!("[[{target}|shown]]"),
                format!("[shown]({target})"),
                format!("<a href=\"{target}\">shown</a>"),
            ] {
                let left = read(&format!("See {link}."), WithheldNames::complete(&[note()]));
                assert_eq!(left, "See .", "{link}");
            }
        }
    }

    /// What stands before or behind the name in the slug, and which name decides.
    #[test]
    fn a_slug_is_hidden_by_the_name_of_a_hidden_page_in_it() {
        let titled = |id, title: &str, public: bool| {
            let mut node = Node::new_with_id(format!("p{id}"), Some(id));
            node.label = title.into();
            if public {
                node.metadata.insert("public".into(), "true".into());
            }
            node
        };
        let graph = GraphData {
            nodes: vec![
                titled(1, "Secret Plan", false),
                titled(2, "Gull", false),
                titled(3, "Caf\u{e9} Noir", false),
                titled(4, "Open Secret Plan", true),
                titled(5, "Gull Watching", true),
                titled(6, "Caf\u{e9} Rouge", true),
                titled(7, "Diary", false),
            ],
            ..GraphData::new()
        };
        let mut graph = graph;
        graph.nodes[6].metadata_id = "Mine/\u{dc}ber Alles".into();
        let names = Arc::new(WithheldNames::complete([]));
        let links = HiddenLinks::for_caller_without(&graph, None, true, names).unwrap();
        for slug in [
            "secret-plan",
            "secret-plan-heading",
            "mine-gull",
            "mine-secret-plan",
            "mine-secret-plan-heading",
            "secret-20plan",
            "mine-secret-20plan",
            "gull",
            "gull-heading",
            "caf-noir",
            "cafe-noir",
            "caf-c3-a9-20noir",
            "cafe-cc-81-20noir",
            "caf-20noir",
            // By its file name alone, in either case.
            "c3-9cber-20alles",
            "c3-bcber-20alles",
        ] {
            assert!(links.hides_slug(slug), "{slug}");
        }
        for slug in [
            "open-secret-plan",
            "open-secret-plan-heading",
            "folder-open-secret-plan",
            "gull-watching",
            "gull-watching-heading",
            "caf-c3-a9-20rouge",
            "cafe-rouge",
            // No folder.
            "folder-gull",
            "folder-secret-plan",
            "secret",
            "plan",
            "secret-planning",
            "tcp-ip",
        ] {
            assert!(!links.hides_slug(slug), "{slug}");
        }
    }

    /// Folders in the Windows way, and blanks in code.
    #[test]
    fn a_folder_before_a_backslash_does_not_hide_the_name_behind_it() {
        let note = WithheldPage {
            path: "working/Gull.md".into(),
            title: Some("Operation Gull".into()),
            ..WithheldPage::default()
        };
        for target in [
            r"Folder\Operation Gull",
            r"Folder\Operation%20Gull.md",
            r"Folder\operation%20gull.md",
            r"Folder\\Operation%20Gull.md",
            r"Folder\Sub\Operation%20Gull.md",
            r".\Operation%20Gull.md",
            r"..\Folder\Operation%20Gull.md#Part",
            "Folder%5COperation%20Gull.md",
        ] {
            for link in [
                format!("[[{target}]]"),
                format!("[x]({target})"),
                format!("[x](<{target}>)"),
                format!("![x]({target} \"it\")"),
            ] {
                let names = WithheldNames::complete([&note]);
                assert_eq!(read(&format!("See {link}."), names), "See .", "{link}");
            }
        }
    }

    /// The search of [`HiddenLinks::hides_slug`] without a limit to the length. With `any_words`
    /// it is the rule from before folders were known: any words can stand before a name, which
    /// needs two of its own then.
    fn hides_slug_by_every_part(links: &HiddenLinks, slug: &str, any_words: bool) -> bool {
        let names = &links.0;
        let words: Vec<&str> = slug.split('-').collect();
        let count = words.len();
        let part = |first: usize, last: usize| words[first..=last].join("-");
        let hidden = |first, last| {
            let part = part(first, last);
            names.hidden.has_slug(&part) || names.withheld.names.has_slug(&part)
        };
        let visible = |first, last| {
            let mut around = (0..=first).flat_map(|a| (last..count).map(move |b| (a, b)));
            around.any(|(a, b)| names.visible.has_slug(&part(a, b)))
        };
        let starts =
            |first: &usize| *first == 0 || any_words || names.is_folder(&words[..*first].join("-"));
        (0..count).filter(starts).any(|first| {
            let shortest = first + usize::from(any_words && first > 0);
            (shortest..count).any(|last| hidden(first, last) && !visible(first, last))
        })
    }

    /// Where a page is: seen by the caller, in the graph and not seen, or not in the graph.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Is {
        Seen,
        Unseen,
        Withheld,
    }

    /// The links of a caller where these are the pages, by path, and these links are on record.
    fn links_in(pages: &[(Is, &str)], written: &[&str]) -> HiddenLinks {
        let nodes = pages
            .iter()
            .zip(1..)
            .filter(|(page, _)| page.0 != Is::Withheld);
        let nodes = nodes.map(|((is, path), id)| {
            let mut node = Node::new_with_id(path.to_string(), Some(id));
            if *is == Is::Seen {
                node.metadata.insert("public".into(), "true".into());
            }
            node
        });
        let graph = GraphData {
            nodes: nodes.collect(),
            ..GraphData::new()
        };
        let withheld = pages.iter().filter(|page| page.0 == Is::Withheld);
        let withheld: Vec<WithheldPage> = withheld
            .map(|(_, path)| WithheldPage {
                path: format!("{path}.md"),
                ..WithheldPage::default()
            })
            .collect();
        let written = written.iter().map(|target| target.to_string());
        let names = WithheldNames::complete(&withheld).with_written(written);
        HiddenLinks::for_caller_without(&graph, None, true, Arc::new(names)).unwrap()
    }

    /// A folder counts whoever sees its pages, and in the spellings of a link; other words do not.
    #[test]
    fn a_name_counts_behind_a_folder_and_not_behind_other_words() {
        let other = "Old Box/\u{dc}ber Uns/Deep/Diary";
        for (plan, folder) in [
            (Is::Withheld, Is::Withheld),
            (Is::Withheld, Is::Unseen),
            (Is::Withheld, Is::Seen),
            (Is::Unseen, Is::Withheld),
            (Is::Unseen, Is::Unseen),
            (Is::Unseen, Is::Seen),
        ] {
            let links = links_in(&[(plan, "Secret Plan"), (folder, other)], &[]);
            let hides = |target: &str| links.hides_slug(&vault_core::slug::slugify(target));
            for folder in [
                "Old Box",
                "\u{dc}ber Uns",
                "U\u{308}ber Uns",
                "Deep",
                "Old Box/\u{dc}ber Uns",
                "\u{dc}ber Uns/Deep",
                "Old Box/\u{dc}ber Uns/Deep",
            ] {
                for target in [
                    format!("{folder}/Secret Plan"),
                    format!("{folder}/Secret Plan#Part"),
                    format!("../{folder}/Secret%20Plan").replace(' ', "%20"),
                    format!("{folder}/Secret Plan").replace('/', "\\"),
                ] {
                    assert!(hides(&target), "{target}");
                }
                let encoded: Vec<_> = folder.split('/').map(urlencoding::encode).collect();
                let target = format!("{}/Secret%20Plan", encoded.join("/"));
                assert!(hides(&target), "{target}");
            }
            for target in [
                "Open Secret Plan",
                "Old Secret Plan",
                "Box Secret Plan",
                "Old Box/Deep/Secret Plan",
                "The Old Box Secret Plan",
                "Deep Old Box Secret Plan",
                "Deep/Plan",
            ] {
                assert!(!hides(target), "{target}");
            }
        }
    }

    /// The folders of a `___` in a file name are folders too.
    #[test]
    fn a_folder_in_a_file_name_is_a_folder() {
        let pages = [
            (Is::Withheld, "Old Box___Diary"),
            (Is::Withheld, "Secret Plan"),
        ];
        assert!(links_in(&pages, &[]).hides_slug("old-box-secret-plan"));
    }

    /// What is on record decides, whatever the slug could be made of as well.
    #[test]
    fn the_link_on_record_decides_alone() {
        let pages = [
            (Is::Withheld, "Secret Plan"),
            (Is::Withheld, "Old Box/Diary"),
        ];
        for (target, goes) in [
            ("Old Box/Secret Plan", true),
            ("Nowhere/Secret Plan", true),
            ("Old Box Secret Plan", false),
            ("Open Secret Plan", false),
            ("Secret Plan B", false),
            // Its slug is that of the page.
            ("Secret/Plan", true),
        ] {
            let slug = vault_core::slug::slugify(target);
            assert_eq!(
                links_in(&pages, &[target]).hides_slug(&slug),
                goes,
                "{target}"
            );
        }
        // One link of several with the slug is enough.
        let both = ["Open Secret Plan", "Open/Secret Plan"];
        assert!(links_in(&pages, &both).hides_slug("open-secret-plan"));
        // The slug of the page itself hides, whatever other name has the same one.
        let accent = [(Is::Withheld, "\u{dc}ber Plan")];
        assert!(links_in(&accent, &["Ber Plan"]).hides_slug("ber-plan"));
    }

    /// Random pages and links, against the rule from before, by which a name counted behind any
    /// words and needed two of its own: only a name of one word behind a folder is hidden now that
    /// was not, and what is shown now does not lead to a hidden page unless nothing tells it,
    /// neither the record nor a folder.
    #[test]
    fn what_the_folders_and_the_record_show_is_another_name() {
        use rand::{rngs::StdRng, seq::SliceRandom, Rng, SeedableRng};
        const WORDS: [&str; 7] = ["Red", "Plan", "Gull", "Old", "Box", "\u{dc}ber", "R&D"];
        const FOLDERS: [&str; 5] = ["Old Box", "Red", "\u{dc}ber Plan", "Notes", "Old Box/Red"];
        const NOWHERE: [&str; 3] = ["Else", "Far Off", "Gull Box"];
        let mut rng = StdRng::seed_from_u64(2040);
        let title = |rng: &mut StdRng| {
            let count = rng.gen_range(1..=3);
            let words: Vec<_> = (0..count).map(|_| *WORDS.choose(rng).unwrap()).collect();
            words.join(" ")
        };
        let (mut cases, mut kept, mut shown) = (0, 0, 0);
        let (mut untold, mut more) = (0, 0);
        while cases < 40_000 {
            let mut titles: Vec<String> = Vec::new();
            let mut pages: Vec<(Is, String)> = Vec::new();
            for _ in 0..rng.gen_range(2..=6) {
                let is = *[Is::Seen, Is::Unseen, Is::Withheld]
                    .choose(&mut rng)
                    .unwrap();
                let title = title(&mut rng);
                if titles.contains(&title) {
                    continue;
                }
                let folder = FOLDERS.choose(&mut rng).filter(|_| rng.gen_bool(0.7));
                pages.push((is, folder.map_or(title.clone(), |f| format!("{f}/{title}"))));
                titles.push(title);
            }
            if pages.iter().all(|(is, _)| *is == Is::Seen) {
                continue;
            }
            let is_folder = |folder: &str| {
                pages.iter().any(|(_, path)| {
                    let above = path.rsplit_once('/').map_or("", |(above, _)| above);
                    format!("/{above}/").contains(&format!("/{folder}/"))
                })
            };
            let name = match rng.gen_bool(0.6) {
                true => titles.choose(&mut rng).unwrap().clone(),
                false => title(&mut rng),
            };
            let folders: &[&str] = if rng.gen_bool(0.7) {
                &FOLDERS
            } else {
                &NOWHERE
            };
            let folder = *folders.choose(&mut rng).unwrap();
            // What the link names, and the folder before it.
            let (folder, name) = match rng.gen_range(0..4) {
                0 => (None, name),
                1 => (None, format!("{folder} {name}").replace('/', " ")),
                _ => (Some(folder), name),
            };
            let mut target = folder.map_or(name.clone(), |f| format!("{f}/{name}"));
            match rng.gen_range(0..5) {
                0 => target = target.replace(' ', "%20"),
                1 => {
                    let parts: Vec<_> = target.split('/').map(urlencoding::encode).collect();
                    target = parts.join("/");
                }
                2 => target = target.nfd().collect(),
                3 => target = target.replace('/', "\\"),
                _ => {}
            }
            let on_record = rng.gen_bool(0.5);
            let mut slug = vault_core::slug::slugify(&target);
            if !on_record && rng.gen_bool(0.3) {
                slug.push_str("-some-part");
            }
            let pages: Vec<(Is, &str)> = pages.iter().map(|(is, p)| (*is, p.as_str())).collect();
            let written: &[&str] = if on_record { &[&target] } else { &[] };
            let links = links_in(&pages, written);
            let goes = on_record && links.cut(&format!("[[{target}]]")).is_empty();
            let before = hides_slug_by_every_part(&links, &slug, true)
                || (goes && !links.0.visible.has_slug(&slug));
            let now = links.hides_slug(&slug);
            cases += 1;
            let of = format!("{target:?} {slug} on record: {on_record}, {pages:?}");
            if now && !before {
                let one_word = pages.iter().any(|(is, path)| {
                    let title = path.rsplit('/').next().unwrap();
                    *is != Is::Seen && !title.contains([' ', '&'])
                });
                assert!(one_word && !on_record, "hidden only now: {of}");
                more += 1;
            }
            kept += usize::from(now);
            if before && !now {
                shown += 1;
                let leads = pages.iter().any(|(is, path)| {
                    *is != Is::Seen && path.rsplit('/').next() == Some(name.as_str())
                });
                if leads {
                    let told = on_record || folder.map_or(true, is_folder);
                    assert!(!told, "leads to a hidden page: {of}");
                    untold += 1;
                }
            }
        }
        println!("{cases} cases, {kept} hidden, {more} only now, {shown} shown now, {untold} of them untold");
        assert!(kept > 5_000 && shown > 1_000 && untold < shown / 2);
    }

    fn links_with(visible: &[&str], hidden: &[&str], withheld: &[&str]) -> HiddenLinks {
        let titled = |(at, title): (usize, &&str), public: bool| {
            let id = at as u32 + if public { 1 } else { 1000 };
            let mut node = Node::new_with_id(format!("p{id}"), Some(id));
            node.label = title.to_string();
            if public {
                node.metadata.insert("public".into(), "true".into());
            }
            node
        };
        let seen = visible.iter().enumerate().map(|one| titled(one, true));
        let unseen = hidden.iter().enumerate().map(|one| titled(one, false));
        let graph = GraphData {
            nodes: seen.chain(unseen).collect(),
            ..GraphData::new()
        };
        let pages: Vec<WithheldPage> = withheld
            .iter()
            .map(|title| WithheldPage {
                // No name of its own: it could be the longest.
                path: String::new(),
                title: Some(title.to_string()),
                ..WithheldPage::default()
            })
            .collect();
        let names = Arc::new(WithheldNames::complete(&pages));
        HiddenLinks::for_caller_without(&graph, None, true, names).unwrap()
    }

    /// Every slug of up to six of these words, with the longest name on either side.
    #[test]
    fn the_length_of_the_names_limits_the_search_and_not_the_answer() {
        let names: [(&[&str], &[&str], &[&str]); 4] = [
            (&["a b"], &["a"], &["b a c b"]),
            (&["c a b a"], &["a b"], &["c"]),
            (&["b"], &["b c a b"], &["a c"]),
            (&["a b c a b"], &["b c"], &["\u{e9}a b"]),
        ];
        let mut slugs = vec![String::new()];
        let mut from = 0;
        for _ in 0..6 {
            let to = slugs.len();
            for at in from..to {
                for word in ["a", "b", "c", ""] {
                    let before = &slugs[at];
                    slugs.push(match at {
                        0 => word.to_string(),
                        _ => format!("{before}-{word}"),
                    });
                }
            }
            from = to;
        }
        let mut hidden = 0;
        for (visible, unseen, withheld) in names {
            let links = links_with(visible, unseen, withheld);
            for slug in &slugs {
                let expected = hides_slug_by_every_part(&links, slug, false);
                assert_eq!(links.hides_slug(slug), expected, "{slug:?} {visible:?}");
                hidden += usize::from(expected);
            }
        }
        assert!(hidden > 1000 && hidden < 4 * slugs.len() - 1000, "{hidden}");
    }

    #[test]
    fn a_slug_as_long_as_the_longest_name_is_looked_up() {
        assert!(links_with(&[], &[], &["Secretplan"]).hides_slug("secretplan"));
        assert!(links_with(&[], &["Secretplan"], &[]).hides_slug("secretplan"));
        let seen = links_with(&["Secretplan"], &["Secretplan"], &[]);
        assert!(!seen.hides_slug("secretplan"));
    }

    /// The slug of a link does not tell a folder from a word of the name; the link does.
    #[test]
    fn an_iri_goes_where_the_link_goes_that_it_was_made_of() {
        let links = |visible: &[&str], withheld: &[&str], written: &[&str]| {
            let mut names = PageNames::clone(&links_with(visible, &[], withheld).0);
            let withheld = WithheldNames::clone(&names.withheld);
            let written = written.iter().map(|target| target.to_string());
            names.withheld = Arc::new(withheld.with_written(written));
            HiddenLinks(Arc::new(names))
        };
        let written = ["TCP/IP", "Folder/Nobody"];
        let hidden = links(&[], &["IP"], &written);
        assert!(hidden.hides_slug("tcp-ip"));
        assert!(!hidden.hides_slug("folder-nobody"));
        // Not on record, or no page of the name is hidden.
        assert!(!links(&[], &["IP"], &[]).hides_slug("tcp-ip"));
        assert!(!links(&[], &["Other"], &written).hides_slug("tcp-ip"));
        // A page the reader sees has the slug, or the name.
        assert!(!links(&["TCP IP"], &["IP"], &written).hides_slug("tcp-ip"));
        assert!(!links(&["IP"], &["IP"], &written).hides_slug("tcp-ip"));
        // The link leads to the hidden page and the slug is that of a visible one as well.
        let mut seen = Node::new_with_id("Net/IP".into(), Some(1));
        seen.metadata.insert("public".into(), "true".into());
        let graph = GraphData {
            nodes: vec![seen],
            ..GraphData::new()
        };
        let note = WithheldPage {
            title: Some("IP".into()),
            ..WithheldPage::default()
        };
        let names = WithheldNames::complete([&note]).with_written(["IP".to_string()]);
        let both = HiddenLinks::for_caller_without(&graph, None, true, Arc::new(names)).unwrap();
        assert_eq!(both.cut("[[IP]]"), "");
        assert!(!both.hides_slug("ip"));
    }

    /// Such a link is a list in JSON as well.
    #[test]
    fn a_value_that_links_to_a_page_called_like_a_number_is_a_link() {
        let hidden = links_with(&["2023"], &["2024"], &["true", "null", "false", "-1.5"]);
        for link in ["2024", "true", "null", "false", "-1.5"] {
            for value in [format!("[[{link}]]"), format!(" [[{link}]] ")] {
                assert_eq!(hidden.cut_value(&value).as_deref(), Some(""), "{value}");
            }
        }
        for value in [
            "[[2023]]",
            "[[2025]]",
            "[[1, 2]]",
            "[[2024, 1]]",
            "[2024]",
            "[true]",
            "[]",
            "[[]]",
        ] {
            assert_eq!(hidden.cut_value(value), None, "{value}");
        }
        // Every link to a page nobody sees goes, and these are still no links.
        let unknown = Arc::new(WithheldNames::unknown());
        let unknown =
            HiddenLinks::for_caller_without(&GraphData::new(), None, true, unknown).unwrap();
        assert_eq!(unknown.cut_value("[[2024]]").as_deref(), Some(""));
        for value in ["[[1, 2]]", "[2024]", "[[1], [2]]", "[[{}]]"] {
            assert_eq!(unknown.cut_value(value), None, "{value}");
        }
    }

    /// Without a limit the first and the last take seconds.
    #[test]
    fn a_very_long_slug_is_judged_at_once() {
        let links = links_with(&["Open Secret Plan"], &["Secret Plan"], &[]);
        let start = std::time::Instant::now();
        let words = vec!["word"; 1500].join("-");
        assert!(!links.hides_slug(&words));
        assert!(!links.hides_slug(&vec!["open-secret-plan"; 150].join("-")));
        assert!(links.hides_slug(&format!("secret-plan-{words}")));
        // Every beginning of it is a folder.
        let deep = format!("{}Diary", "word/".repeat(1500));
        let deep = links_in(&[(Is::Unseen, &deep), (Is::Unseen, "Secret Plan")], &[]);
        assert!(!deep.hides_slug(&words));
        let took = start.elapsed();
        assert!(took < std::time::Duration::from_secs(1), "{took:?}");
    }

    #[test]
    fn a_page_nobody_wrote_stays_named_and_a_visible_one_wins() {
        let text = "[[Not written yet]], [x](files/a.pdf), [[Stays]]";
        assert_eq!(read(text, WithheldNames::complete(&[note()])), text);
        let twin = WithheldPage {
            path: "working/Other/Stays.md".into(),
            ..WithheldPage::default()
        };
        assert_eq!(
            read("[[Stays]]", WithheldNames::complete(&[twin])),
            "[[Stays]]"
        );
    }

    #[test]
    fn a_note_that_shares_a_name_with_a_visible_page_keeps_its_other_names_hidden() {
        let namesake = WithheldPage {
            path: "working/Ns/Stays.md".into(),
            identity: Some("Ns/Stays".into()),
            title: Some("Stays".into()),
            aliases: vec!["Second name".into()],
            ..WithheldPage::default()
        };
        assert_eq!(
            read(
                "[[Stays]], [[Ns/Stays]], [[Second name]], [x](working/Ns/Stays.md)",
                WithheldNames::complete(&[namesake])
            ),
            "[[Stays]], [[Ns/Stays]], , "
        );
    }

    /// A value is checked like the text around it would be, whatever it starts with.
    #[test]
    fn a_value_loses_what_a_text_loses() {
        let links = |names| HiddenLinks::for_caller_without(&GraphData::new(), None, true, names);
        let links = links(Arc::new(WithheldNames::complete([&note()]))).unwrap();
        for target in [
            "My Plan",
            "My%20Plan.md",
            "../working/Diary/My%20Plan.md",
            r"Diary\My%20Plan.md",
            r"Elsewhere\My%20Plan.md",
            "Elsewhere/my-plan.md#Part",
            "What%20I%20want",
            "Second, Name",
        ] {
            for link in [
                format!("[[{target}]]"),
                format!("![[{target}|it]]"),
                format!("[it]({target})"),
                format!("![it](<{target}> \"it\")"),
                format!("[it]: <{target}>"),
                format!("[{target}]"),
                format!("<a href=\"{target}\">it</a>"),
            ] {
                assert_eq!(links.cut_value(&link).as_deref(), Some(""), "{link}");
                let left = links.cut_value(&format!("{link} and more"));
                assert_eq!(left.as_deref(), Some(" and more"), "{link}");
                let list = serde_json::json!([link, "Robots"]).to_string();
                let left = links.cut_value(&list);
                assert_eq!(left.as_deref(), Some(r#"["Robots"]"#), "{list}");
                let map = serde_json::json!({ "a": link, "b": 1 }).to_string();
                let left = links.cut_value(&map);
                assert_eq!(left.as_deref(), Some(r#"{"b":1}"#), "{map}");
            }
        }
    }

    #[test]
    fn a_value_in_brackets_that_names_nobody_stays() {
        let names = Arc::new(WithheldNames::complete([&note()]));
        let links = HiddenLinks::for_caller_without(&GraphData::new(), None, true, names).unwrap();
        for value in [
            "[Draft] Something",
            "[Draft]: Something",
            "[Draft]",
            "[x]",
            "[ ] My Plan",
            "[1] and [2]",
            "[a, b]",
            "[",
            "[]",
            "[[Not written yet]]",
            "[it](Another%20Page.md)",
            "[it](https://example.org/My%20Plan)",
            "{x}",
            "{x} Something",
            "{",
            "{}",
            // Lists and maps in JSON, byte for byte: a name without a link stays.
            r#"["Robots", "My Plan"]"#,
            r#"[ "b",  "a" ]"#,
            "[1, 2.50, null]",
            r#"[["a"], {"b": "[Draft] c"}]"#,
            r#"{ "b": 1, "a": "My Plan" }"#,
        ] {
            assert_eq!(links.cut_value(value), None, "{value}");
        }
    }

    #[test]
    fn without_a_complete_record_only_links_to_visible_pages_stay() {
        assert_eq!(
            read(
                "[[Stays]], [[#Part]], [web](https://example.org/a), [[Not written yet]], \
                 [n](Nobody.md), obsidian://open?file=Nobody, [a]: My Plan",
                WithheldNames::unknown()
            ),
            "[[Stays]], [[#Part]], [web](https://example.org/a), , ,  "
        );
    }

    #[test]
    fn the_same_graph_comes_back_when_no_text_changes() {
        let g = only_page("See [[Stays]].");
        let out = view_with(&g, None, true, WithheldNames::complete(&[note()]));
        assert!(Arc::ptr_eq(&g, &out));
        assert!(Arc::ptr_eq(
            &g,
            &view_with(&g, None, true, WithheldNames::unknown())
        ));
    }

    /// What it costs to judge the class IRIs of a store. Run with `--ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn cost_of_judging_class_iris() {
        let pages: Vec<WithheldPage> = (0..30_000)
            .map(|i| WithheldPage {
                path: format!("working/Diary/Private note number {i}.md"),
                ..WithheldPage::default()
            })
            .collect();
        let start = std::time::Instant::now();
        let names = Arc::new(WithheldNames::complete(&pages));
        println!("names of 30,000 notes: {:?}", start.elapsed());
        let links = HiddenLinks::for_caller_without(&GraphData::new(), None, true, names).unwrap();
        for words in ["", "-of-a-page-with-a-long-name-of-twelve-words"] {
            let slugs: Vec<String> = (0..36_000).map(|i| format!("class-{i}{words}")).collect();
            let start = std::time::Instant::now();
            let hidden = slugs.iter().filter(|slug| links.hides_slug(slug)).count();
            println!(
                "36,000 slugs{words}: {:?}, {hidden} hidden",
                start.elapsed()
            );
        }
    }

    /// What a view costs with many private notes. Run with `--ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn cost_with_a_hundred_thousand_names() {
        let pages: Vec<WithheldPage> = (0..100_000)
            .map(|i| WithheldPage {
                path: format!("working/Diary/Private note number {i}.md"),
                identity: Some(format!("Diary/Private note number {i}")),
                title: Some(format!("Title of private note {i}")),
                aliases: vec![format!("Alias {i}")],
                ..WithheldPage::default()
            })
            .collect();
        let mut g = GraphData::default();
        for i in 0..10_000u32 {
            let mut node = Node::new_with_id(format!("Ns/Page {i}"), None);
            node.id = i + 1;
            node.label = format!("Page {i}");
            node.metadata.insert("public".into(), "true".into());
            node.metadata.insert(
                "definition".into(),
                format!(
                    "About [[Page {}]] and [[Nobody {i}]], [web](https://example.org).",
                    i / 2
                ),
            );
            // As a page of the corpus has them; a tenth links to a private note.
            for (key, value) in [
                ("type", "page".to_string()),
                ("source_file", format!("Ns/Page {i}.md")),
                ("domain", "infrastructure".to_string()),
                ("source_domain", "ai".to_string()),
                ("maturity", "established".to_string()),
                ("tags", "one, two, three".to_string()),
                ("is_subclass_of", format!("[[Page {}]]", i / 3)),
                ("aliases", format!("[\"Other name {i}\"]")),
                ("last_modified", "2026-12-24T10:00:00Z".to_string()),
                ("slug", format!("page-{i}")),
            ] {
                node.metadata.insert(key.into(), value);
            }
            if i % 10 == 0 {
                node.metadata
                    .insert("source".into(), format!("[[Private note number {i}]]"));
            }
            g.nodes.push(node);
        }
        let g = Arc::new(g);
        let time = |what: &str, run: &dyn Fn()| {
            let start = std::time::Instant::now();
            run();
            println!("{what}: {:?}", start.elapsed());
        };
        time("build the set", &|| {
            WithheldNames::complete(&pages);
        });
        let many = Arc::new(WithheldNames::complete(&pages));
        let none = Arc::new(WithheldNames::complete([]));
        for (what, names) in [("100,000 notes", &many), ("no notes", &none)] {
            for (sight, hidden) in [("all visible", 0), ("one page hidden", 1)] {
                let mut g = Arc::new((*g).clone());
                let look = |g: &Arc<GraphData>| {
                    subgraph_without(g, |n| n.id != hidden, Arc::clone(names));
                };
                time(&format!("{what}, {sight}: first view"), &|| look(&g));
                time(&format!("{what}, {sight}: again"), &|| look(&g));
                Arc::make_mut(&mut g).nodes[7].data.x += 1.0;
                time(&format!("{what}, {sight}: a node moved"), &|| look(&g));
            }
        }
    }

    /// What is asked for all the time stays, however many others come and go.
    #[test]
    fn the_one_not_asked_for_longest_makes_room() {
        let recent = Recent(Mutex::new(Vec::new()));
        let most = Recent::<usize>::MOST;
        for one in 0..3 * most {
            recent.keep(one, |_| true);
            assert_eq!(recent.find(|kept| *kept == 0), Some(0), "after {one}");
        }
        let last = 3 * most - 1;
        assert_eq!(recent.find(|kept| *kept == last), Some(last));
        assert_eq!(recent.find(|kept| *kept == last - most), None);
        assert_eq!(recent.0.lock().unwrap().len(), most);
    }

    /// A view is kept only for the graph, the reader and the record it was made for.
    #[test]
    fn a_kept_view_is_not_served_for_anything_else() {
        let page = |id: u32, name: &str, public: bool, definition: &str| {
            let mut node = Node::new_with_id(name.into(), Some(id));
            node.label = name.into();
            node.metadata.insert("public".into(), public.to_string());
            node.metadata.insert("definition".into(), definition.into());
            node
        };
        let mut graph = Arc::new(GraphData {
            nodes: vec![
                page(1, "Open", true, "See [[Note]] and [[Shut]]."),
                page(2, "Shut", false, "Mine."),
            ],
            ..GraphData::default()
        });
        let note = [WithheldPage {
            path: "working/Note.md".into(),
            ..WithheldPage::default()
        }];
        let with = Arc::new(WithheldNames::complete(&note));
        let without = Arc::new(WithheldNames::complete([]));
        let look = |graph: &Arc<GraphData>, all: bool, names: &Arc<WithheldNames>| {
            subgraph_without(
                graph,
                |n| all || node_is_visible(n, None),
                Arc::clone(names),
            )
        };
        let says = |view: &GraphData| view.nodes[0].metadata["definition"].clone();

        let first = look(&graph, false, &with);
        assert_eq!(says(&first), "See  and .");
        assert!(Arc::ptr_eq(&first, &look(&graph, false, &with)), "kept");
        // Another reader, another record.
        assert_eq!(says(&look(&graph, true, &with)), "See  and [[Shut]].");
        assert_eq!(says(&look(&graph, false, &without)), "See [[Note]] and .");
        assert!(Arc::ptr_eq(&graph, &look(&graph, true, &without)));

        // A node moves in place: the text is the same, the place is the new one.
        Arc::make_mut(&mut graph).nodes[0].data.x = 7.5;
        let moved = look(&graph, false, &with);
        assert_eq!(
            (says(&moved).as_str(), moved.nodes[0].data.x),
            ("See  and .", 7.5)
        );
        // A text changes, and a page is made public.
        let nodes = &mut Arc::make_mut(&mut graph).nodes;
        nodes[0]
            .metadata
            .insert("domain".into(), "x [[Note]]".into());
        nodes[1].metadata.insert("public".into(), "true".into());
        let last = look(&graph, false, &with);
        assert_eq!(says(&last), "See  and [[Shut]].");
        assert_eq!(last.nodes[0].metadata["domain"], "x ");
        assert_eq!(last.nodes.len(), 2);
        assert!(!hides_nodes(&graph, None, true), "only a text changed");
    }
}

#[cfg(test)]
mod flag_tests {
    use super::parse_visibility_flag;

    /// The secure-by-default truth table. Pure: no process env is touched.
    #[test]
    fn parse_visibility_flag_defaults_on_and_honours_opt_out() {
        assert!(
            parse_visibility_flag(None),
            "absent value must default the filter ON"
        );
        for on in ["1", "true", "on", "yes", "TRUE", "  1  ", "banana", ""] {
            assert!(
                parse_visibility_flag(Some(on)),
                "{on:?} must leave the filter ON"
            );
        }
        for off in ["0", "false", "off", "no", "FALSE", "  off  ", "No"] {
            assert!(
                !parse_visibility_flag(Some(off)),
                "{off:?} must turn the filter OFF"
            );
        }
    }
}
