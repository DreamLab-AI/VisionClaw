//! What a stored share or export may still show when it is opened.
//!
//! The file is the maker's view of the day it was made (ADR-060). It is never rewritten. When it
//! is opened, the pages that are gone, or that its maker could not see any more, are left out,
//! with their links and the mentions of their names (ADR-2269).

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{anyhow, bail, Context, Result};
use visionclaw_domain::models::edge::Edge;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::graph_export::{ExportFormat, SharedGraph};
use visionclaw_domain::models::node::Node;
use visionclaw_domain::utils::visibility_filter::{
    node_is_visible, subgraph_without, HiddenLinks, SLUG_KEY,
};
use visionclaw_domain::utils::withheld_names::withheld_names_ever;

use crate::adapters::SqliteShareRepository;
use crate::services::graph_serialization::{dot_quoted, dot_unquoted};
use crate::services::page_claims::FILE_TOKEN_KEY;

/// A stored file as it may be shown today.
#[derive(Debug)]
pub struct Contents {
    pub bytes: Vec<u8>,
    /// How many nodes were left out.
    pub left_out: usize,
}

/// Which page each node of a stored GEXF or DOT file was, by its number in the file: the identity,
/// whether a corpus page was behind it, and the token of the page's file. Those formats have no
/// place for it, so it lies beside the file ([`pages_path`]) and is never given out.
pub type Pages = HashMap<String, (String, bool, Option<String>)>;

/// The record to store with a file of `graph`; `None` for a format that needs none.
pub fn pages_of(graph: &GraphData, format: &ExportFormat) -> Option<Pages> {
    let entry = |n: &Node| {
        let token = file_token(n).map(str::to_string);
        (n.id.to_string(), (n.metadata_id.clone(), is_page(n), token))
    };
    matches!(format, ExportFormat::Gexf | ExportFormat::Dot)
        .then(|| graph.nodes.iter().map(entry).collect())
}

/// Where the record of the stored file `file` lies.
pub fn pages_path(file: &Path) -> PathBuf {
    let mut path = file.as_os_str().to_owned();
    path.push(".pages.json");
    path.into()
}

/// An entry of a stored record. The first records had no token.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum StoredPage {
    WithToken(String, bool, Option<String>),
    WithoutToken(String, bool),
}

/// The record of the stored file `file`; `None` for a file made before there were any.
pub fn read_pages(file: &Path) -> Result<Option<Pages>> {
    match std::fs::read(pages_path(file)) {
        Ok(bytes) => {
            let stored: HashMap<String, StoredPage> = serde_json::from_slice(&bytes)?;
            let page = |page| match page {
                StoredPage::WithToken(identity, was_page, token) => (identity, was_page, token),
                StoredPage::WithoutToken(identity, was_page) => (identity, was_page, None),
            };
            let pages = stored.into_iter().map(|(id, stored)| (id, page(stored)));
            Ok(Some(pages.collect()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Delete a stored file with its record. One that is gone already counts as removed.
pub fn remove_stored(file: &Path) -> std::io::Result<()> {
    let remove = |path: &Path| match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    let record = remove(&pages_path(file));
    remove(file).and(record)
}

/// Why a share's record was kept.
#[derive(Debug, thiserror::Error)]
pub enum ShareRemovalError {
    #[error("its file was not removed: {0}")]
    File(#[from] std::io::Error),
    #[error("its file is gone but its record was not: {0}")]
    Record(#[from] crate::adapters::sqlite_share_repository::ShareStoreError),
}

/// Remove a share that is served to nobody any more: its files, then its row. The files go
/// first: a share whose file cannot be removed keeps its row, and with it the file's name, to be
/// tried again. A file that is already gone counts as removed.
pub async fn remove_share(
    store: &SqliteShareRepository,
    share: &SharedGraph,
) -> std::result::Result<(), ShareRemovalError> {
    remove_stored(share.file_path.as_ref())?;
    Ok(store.delete_row(share.id).await?)
}

/// Remove the shares that have expired ([`remove_share`]). An expired share is refused whether
/// or not its file is still there.
pub async fn sweep_expired_shares(store: &SqliteShareRepository) {
    let expired = match store.expired(chrono::Utc::now()).await {
        Ok(expired) => expired,
        Err(e) => return log::warn!("expired-share sweep failed: {e}"),
    };
    let mut removed = 0;
    for share in expired {
        // Neither the file nor the share is named: both lead to somebody's pages.
        if let Err(e) = remove_share(store, &share).await {
            log::warn!("an expired share keeps its record, {e}");
        } else {
            removed += 1;
        }
    }
    if removed > 0 {
        log::info!("removed {removed} expired graph shares");
    }
}

/// [`sweep_expired_shares`] once every `every`, for as long as the server runs.
pub fn sweep_expired_shares_every(
    store: Arc<SqliteShareRepository>,
    every: std::time::Duration,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            sweep_expired_shares(&store).await;
        }
    })
}

/// The stored file `bytes` without the pages that `maker` could not see in `today`, the whole
/// present graph. The same bytes if nothing is left out. An error means that the file must not be
/// shown: it could not be read, so nobody knows what it holds.
///
/// JSON holds whole nodes and is judged by page identity, and so are GEXF and DOT if `pages` was
/// recorded with them. If the page has another token today, it is shown only if it says nothing that
/// today's page does not say, and its links only if they are there today. GEXF and DOT without a
/// record name a node only by its title: every node is left out whose title the maker does not see
/// today, and every link unless the maker sees one between two nodes of these titles. GraphML and
/// CSV hold node numbers and weights, which name no page, and stay as they are. A title loses its
/// links to pages the maker does not see today.
pub fn as_of_today(
    bytes: Vec<u8>,
    pages: Option<&Pages>,
    compressed: bool,
    format: &ExportFormat,
    today: &GraphData,
    maker: Option<&str>,
    filter_on: bool,
) -> Result<Contents> {
    if matches!(format, ExportFormat::Graphml | ExportFormat::Csv) {
        return Ok(Contents { bytes, left_out: 0 });
    }
    let text = if compressed {
        let mut text = String::new();
        flate2::read::GzDecoder::new(bytes.as_slice()).read_to_string(&mut text)?;
        text
    } else {
        std::str::from_utf8(&bytes)?.to_string()
    };
    let today = Today::new(today, maker, filter_on);
    let reduced = match format {
        ExportFormat::Gexf => gexf_as_of(&text, pages, &today),
        ExportFormat::Dot => dot_as_of(&text, pages, &today),
        _ => json_as_of(&text, &today),
    };
    let Some((text, left_out)) = reduced? else {
        return Ok(Contents { bytes, left_out: 0 });
    };
    let bytes = if compressed {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(text.as_bytes())?;
        encoder.finish()?
    } else {
        text.into_bytes()
    };
    Ok(Contents { bytes, left_out })
}

/// The new text with the number of nodes left out; `None` if there is nothing to leave out.
type Reduced = Option<(String, usize)>;

/// The present graph as the maker of a file sees it.
struct Today<'a> {
    graph: &'a GraphData,
    /// The nodes by identity, with whether the maker sees them.
    nodes: HashMap<&'a str, Vec<(&'a Node, bool)>>,
    /// How many nodes of each title the maker sees.
    titles: HashMap<&'a str, usize>,
    /// The titles at the ends of the links the maker sees, both ways round.
    links: HashSet<(&'a str, &'a str)>,
    /// The links the maker may not see, for a title that has one.
    hidden_links: Option<HiddenLinks>,
}

impl<'a> Today<'a> {
    fn new(graph: &'a GraphData, maker: Option<&str>, filter_on: bool) -> Self {
        let mut nodes: HashMap<&str, Vec<_>> = HashMap::new();
        let mut titles = HashMap::new();
        let mut seen_titles = HashMap::new();
        for node in &graph.nodes {
            let seen = !filter_on || node_is_visible(node, maker);
            nodes
                .entry(node.metadata_id.as_str())
                .or_default()
                .push((node, seen));
            if seen {
                *titles.entry(node.label.as_str()).or_default() += 1;
                seen_titles.insert(node.id, node.label.as_str());
            }
        }
        let links = graph
            .edges
            .iter()
            .filter_map(|e| Some((*seen_titles.get(&e.source)?, *seen_titles.get(&e.target)?)))
            .flat_map(|(a, b)| [(a, b), (b, a)])
            .collect();
        Self {
            graph,
            nodes,
            titles,
            links,
            hidden_links: HiddenLinks::for_caller_without(
                graph,
                maker,
                filter_on,
                withheld_names_ever(),
            ),
        }
    }

    /// The title of the node `id` of a file if it loses a link: what is left of it, or else the
    /// name of its page, or its number.
    fn cut_title(&self, id: &str, title: &str, pages: Option<&Pages>) -> Option<String> {
        let left = self.hidden_links.as_ref()?.cut_value(title)?;
        let left = Some(left).filter(|t| !t.trim().is_empty());
        Some(left.unwrap_or_else(|| page_name(id, pages)))
    }

    /// Whether the title `written` in a DOT file means one thing with quoting and another without
    /// it, and names a page the maker does not see in either. Nobody can say then what to cut.
    fn dot_title_is_undecidable(&self, written: &str) -> bool {
        let unquoted = dot_unquoted(written);
        let hidden = self.hidden_links.as_ref().filter(|_| unquoted != written);
        let names_one = |title| hidden.is_some_and(|links| links.cut_value(title).is_some());
        names_one(written) || names_one(&unquoted)
    }

    /// Whether the slug of `node`, as it is stored, may have been made of a title that has been cut
    /// since: it is not of the title beside it, and is not one the author gave today's page.
    fn slug_of_former_title(&self, node: &Node) -> bool {
        let of = |title: &str| vault_core::slug::slugify(title);
        node.metadata.get(SLUG_KEY).is_some_and(|slug| {
            let authored = self.page(&node.metadata_id).is_some_and(|now| {
                now.metadata.get(SLUG_KEY) == Some(slug) && *slug != of(&now.label)
            });
            *slug != of(&node.label) && !authored
        })
    }

    /// The title of a node in a DOT file. The first files have it as it is, without quoting.
    fn dot_title(&self, written: &str) -> String {
        if self.titles.contains_key(written) {
            written.to_string()
        } else {
            dot_unquoted(written)
        }
    }

    /// The page of this identity that the maker sees.
    fn page(&self, identity: &str) -> Option<&'a Node> {
        let same = self.nodes.get(identity)?.iter();
        let mut pages = same.filter(|(now, seen)| *seen && is_page(now));
        pages.next().map(|(now, _)| *now)
    }

    /// A page stays while a page of that identity is seen. A node that never was a page (an agent,
    /// a class without one) stays unless it is there and hidden: it has nothing to be withdrawn.
    fn keeps(&self, identity: &str, was_page: bool) -> bool {
        if was_page {
            return self.page(identity).is_some();
        }
        let same = self.nodes.get(identity);
        same.is_none_or(|same| same.iter().any(|(_, seen)| *seen))
    }

    fn keeps_node(&self, node: &Node) -> bool {
        self.keeps(&node.metadata_id, is_page(node))
    }

    /// The links the maker sees, by the identities of their ends and what they say.
    fn links_by_identity(&self) -> HashSet<LinkKey<'a>> {
        let seen: HashMap<u32, &str> = self
            .nodes
            .values()
            .flatten()
            .filter(|(_, seen)| *seen)
            .map(|(node, _)| (node.id, node.metadata_id.as_str()))
            .collect();
        let ends = |e: &'a Edge| Some((*seen.get(&e.source)?, *seen.get(&e.target)?, e));
        let links = self.graph.edges.iter().filter_map(ends);
        links.map(|(a, b, e)| link_key(a, b, e)).collect()
    }

    /// The present nodes that the maker does not see.
    fn hidden(&self) -> impl Iterator<Item = &'a Node> + '_ {
        let hidden = self.nodes.values().flatten().filter(|(_, seen)| !seen);
        hidden.map(|(node, _)| *node)
    }

    /// What must go from a file that holds a node as `(id, title)` and a link as two ids.
    fn unseen<'t>(
        &self,
        nodes: &'t [(&'t str, String)],
        links: &[(&'t str, &'t str)],
        pages: Option<&Pages>,
    ) -> Unseen<'t> {
        if let Some(pages) = pages {
            let titles: HashMap<&str, &str> = nodes
                .iter()
                .map(|(id, title)| (*id, title.as_str()))
                .collect();
            // The pages that another file may have today. Their title has to be today's.
            let in_doubt: HashSet<&str> = titles
                .keys()
                .copied()
                .filter(|id| {
                    pages.get(*id).is_some_and(|(identity, was_page, token)| {
                        let now = self.page(identity).filter(|_| *was_page);
                        now.is_some_and(|now| file_token(now) != token.as_deref())
                    })
                })
                .collect();
            let gone = |id: &str| {
                // A node without an entry cannot be judged.
                pages.get(id).is_none_or(|(identity, was_page, _)| {
                    let title_now = || self.page(identity).map(|now| now.label.as_str());
                    !self.keeps(identity, *was_page)
                        || in_doubt.contains(id) && title_now() != titles.get(id).copied()
                })
            };
            let nodes: HashSet<&str> = titles.keys().copied().filter(|id| gone(id)).collect();
            let gone = |(a, b): &&(&str, &str)| {
                let there_today = || {
                    let ends = titles.get(a).zip(titles.get(b));
                    ends.is_some_and(|(a, b)| self.links.contains(&(*a, *b)))
                };
                nodes.contains(a)
                    || nodes.contains(b)
                    || (in_doubt.contains(a) || in_doubt.contains(b)) && !there_today()
            };
            let links = links.iter().filter(gone).copied().collect();
            return Unseen { nodes, links };
        }
        // Titles are not unique: if the file has more nodes of one title than the maker sees
        // today, nobody can say which of them is gone.
        let mut held: HashMap<&str, usize> = HashMap::new();
        for (_, title) in nodes {
            *held.entry(title).or_default() += 1;
        }
        let kept: HashMap<&str, &str> = nodes
            .iter()
            .map(|(id, title)| (*id, title.as_str()))
            .filter(|(_, title)| held[title] <= self.titles.get(title).copied().unwrap_or(0))
            .collect();
        // Nor can anybody say whether a node that stays was the page seen today or one that is
        // gone, so a link must be there today.
        let seen = |(a, b): &&(&str, &str)| {
            let ends = kept.get(a).zip(kept.get(b));
            ends.is_some_and(|(a, b)| self.links.contains(&(*a, *b)))
        };
        Unseen {
            nodes: nodes
                .iter()
                .map(|(id, _)| *id)
                .filter(|id| !kept.contains_key(id))
                .collect(),
            links: links.iter().filter(|l| !seen(l)).copied().collect(),
        }
    }
}

/// The nodes and links of a file that are left out.
struct Unseen<'t> {
    nodes: HashSet<&'t str>,
    links: HashSet<(&'t str, &'t str)>,
}

impl Unseen<'_> {
    fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.links.is_empty()
    }
}

/// The two ends of a link and what it says: its type and its property.
type LinkKey<'t> = (&'t str, &'t str, Option<&'t str>, Option<&'t str>);

fn link_key<'t>(source: &'t str, target: &'t str, link: &'t Edge) -> LinkKey<'t> {
    let property = link.owl_property_iri.as_deref();
    (source, target, link.edge_type.as_deref(), property)
}

/// Whether a corpus page is behind this node. Every page the sync stores names its file; the other
/// keys and types are those of the older loaders.
fn is_page(node: &Node) -> bool {
    let page_type = |t: &str| t == "page" || t == "ontology_node";
    ["source_file", "file_name", "page_iri"]
        .iter()
        .any(|key| node.metadata.contains_key(*key))
        || node.node_type.as_deref().is_some_and(page_type)
        || node.metadata.get("type").is_some_and(|t| page_type(t))
}

/// The token of the file this node was read from.
fn file_token(node: &Node) -> Option<&str> {
    node.metadata.get(FILE_TOKEN_KEY).map(String::as_str)
}

/// Whether `then` says nothing of its page that `now` does not say, whatever their tokens.
fn says_no_more(then: &Node, now: &Node) -> bool {
    then.label == now.label
        && then.owl_class_iri == now.owl_class_iri
        && then.node_type == now.node_type
        && then.group == now.group
        && then
            .metadata
            .iter()
            .all(|(key, value)| key == FILE_TOKEN_KEY || now.metadata.get(key) == Some(value))
}

/// The pages of a share that another file may have today.
#[derive(Default)]
struct InDoubt {
    other_words: HashSet<u32>,
    same_words: HashSet<u32>,
}

/// Compare the pages of `stored` with those of today whose token is another one. Then another file
/// has the page, or the share is from before there were tokens, or the server lost its record of
/// them: only the words can tell. Both texts go through the link filter together, so a link that it
/// takes out of one is no difference. `spare` and above are the numbers already lent.
fn in_doubt(stored: &GraphData, spare: u32, today: &Today) -> InDoubt {
    let mut pairs = Vec::new();
    let mut both = stored.clone();
    let used: HashSet<u32> = stored.nodes.iter().map(|n| n.id).collect();
    let mut numbers = (0..spare).rev().filter(|id| !used.contains(id));
    for node in &stored.nodes {
        let now = today.page(&node.metadata_id).filter(|_| is_page(node));
        if let Some(now) = now.filter(|now| file_token(now) != file_token(node)) {
            let mut now = now.clone();
            let Some(id) = numbers.next() else { break };
            now.id = id;
            pairs.push((node.id, id));
            both.nodes.push(now);
        }
    }
    if pairs.is_empty() {
        return InDoubt::default();
    }
    let present: HashSet<u32> = pairs.iter().map(|(_, now)| *now).collect();
    let cleaned = subgraph_without(
        &Arc::new(both),
        |node| present.contains(&node.id) || today.keeps_node(node),
        withheld_names_ever(),
    );
    let by_id: HashMap<u32, &Node> = cleaned.nodes.iter().map(|n| (n.id, n)).collect();
    let (same, other) = pairs.into_iter().partition::<Vec<_>, _>(|(then, now)| {
        let texts = by_id.get(then).zip(by_id.get(now));
        texts.is_some_and(|(then, now)| says_no_more(then, now))
    });
    InDoubt {
        other_words: other.into_iter().map(|(then, _)| then).collect(),
        same_words: same.into_iter().map(|(then, _)| then).collect(),
    }
}

fn json_as_of(text: &str, today: &Today) -> Result<Reduced> {
    let mut file: serde_json::Map<String, serde_json::Value> = serde_json::from_str(text)?;
    let Some(nodes) = file.get("nodes") else {
        // No node, so no link either; anything else is not a file this server wrote.
        if file.is_empty() {
            return Ok(None);
        }
        bail!("no nodes in the stored graph");
    };
    let nodes: Vec<Node> = serde_json::from_value(nodes.clone())?;
    let edges: Vec<Edge> = match file.get("edges") {
        Some(edges) => serde_json::from_value(edges.clone())?,
        None => Vec::new(),
    };
    let held = nodes.len();
    let before = serde_json::to_value(&nodes)?;
    let mut stored = GraphData {
        nodes,
        edges,
        ..GraphData::new()
    };
    // A page that is hidden today can be named in the file without being in it. It lends its
    // names, under a number that no node of the file has, and is itself not kept.
    let used: HashSet<u32> = stored.nodes.iter().map(|n| n.id).collect();
    let numbers = (0..=u32::MAX).rev().filter(|id| !used.contains(id));
    let hidden = today.hidden().filter(|n| !today.keeps_node(n));
    let mut spare = u32::MAX;
    stored.nodes.extend(numbers.zip(hidden).map(|(id, node)| {
        let mut node = node.clone();
        node.id = id;
        spare = id;
        node
    }));
    let in_doubt = in_doubt(&stored, spare, today);
    let links_now = (!in_doubt.same_words.is_empty()).then(|| today.links_by_identity());
    let identities: HashMap<u32, String> = stored
        .nodes
        .iter()
        .map(|n| (n.id, n.metadata_id.clone()))
        .collect();
    let kept = subgraph_without(
        &Arc::new(stored),
        |node| today.keeps_node(node) && !in_doubt.other_words.contains(&node.id),
        withheld_names_ever(),
    );
    let held_links = kept.edges.len();
    let mut nodes = kept.nodes.clone();
    for node in &mut nodes {
        if today.slug_of_former_title(node) {
            node.metadata.remove(SLUG_KEY);
        }
    }
    let links: Vec<&Edge> = kept
        .edges
        .iter()
        .filter(|e| {
            let Some(now) = &links_now else {
                return true;
            };
            let doubtful = [e.source, e.target]
                .iter()
                .any(|end| in_doubt.same_words.contains(end));
            let ends = identities.get(&e.source).zip(identities.get(&e.target));
            !doubtful || ends.is_some_and(|(a, b)| now.contains(&link_key(a, b, e)))
        })
        .collect();
    // No node is gone or changed, so no link went with one.
    if serde_json::to_value(&nodes)? == before && links.len() == held_links {
        return Ok(None);
    }
    file.insert("nodes".into(), serde_json::to_value(&nodes)?);
    file.insert("edges".into(), serde_json::to_value(&links)?);
    if let Some(metadata) = file.get_mut("metadata").and_then(|m| m.as_object_mut()) {
        metadata.insert("node_count".into(), nodes.len().into());
        metadata.insert("edge_count".into(), links.len().into());
    }
    let text = crate::utils::json::to_json_pretty(&file)?;
    Ok(Some((text, held - nodes.len())))
}

/// What stands for the title of the node `id` of a file: the name of its page, or its number.
fn page_name(id: &str, pages: Option<&Pages>) -> String {
    let identity = pages.and_then(|pages| pages.get(id)).map(|page| &page.0);
    let leaf = identity.and_then(|identity| identity.rsplit('/').next());
    leaf.unwrap_or(id).to_string()
}

/// The titles of `nodes` that lose a link, by node id, as they are without it.
fn cut_titles<'t>(
    nodes: &'t [(&'t str, String)],
    pages: Option<&Pages>,
    today: &Today,
) -> HashMap<&'t str, String> {
    let cut = |(id, title): &'t (&'t str, String)| Some((*id, today.cut_title(id, title, pages)?));
    nodes.iter().filter_map(cut).collect()
}

fn gexf_as_of(text: &str, pages: Option<&Pages>, today: &Today) -> Result<Reduced> {
    use xml::reader::{ParserConfig, XmlEvent};

    let events = ParserConfig::new()
        .trim_whitespace(true)
        .create_reader(text.as_bytes())
        .into_iter()
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let attribute = |event: &XmlEvent, element: &str, key: &str| match event {
        XmlEvent::StartElement {
            name, attributes, ..
        } if name.local_name == element => Some(
            attributes
                .iter()
                .find(|a| a.name.local_name == key)
                .map(|a| a.value.clone())
                .ok_or_else(|| anyhow!("a {element} without {key}")),
        ),
        _ => None,
    };
    let all = |element: &str, key: &str| {
        let values = events.iter().filter_map(|e| attribute(e, element, key));
        values.collect::<Result<Vec<String>>>()
    };
    let ids = all("node", "id")?;
    let nodes: Vec<_> = ids
        .iter()
        .map(String::as_str)
        .zip(all("node", "label")?)
        .collect();
    let (sources, targets) = (all("edge", "source")?, all("edge", "target")?);
    let links: Vec<_> = sources
        .iter()
        .map(String::as_str)
        .zip(targets.iter().map(String::as_str))
        .collect();
    let unseen = today.unseen(&nodes, &links, pages);
    let titles = cut_titles(&nodes, pages, today);
    if unseen.is_empty() && titles.is_empty() {
        return Ok(None);
    }

    let mut out = Vec::new();
    let mut writer = xml::writer::EmitterConfig::new()
        .perform_indent(true)
        .create_writer(&mut out);
    // How deep the reader is inside an element that is left out.
    let mut skipped = 0usize;
    let mut links = links.iter();
    let mut link_number = 0usize;
    for event in &events {
        let gone = if let Some(id) = attribute(event, "node", "id") {
            unseen.nodes.contains(id?.as_str())
        } else if attribute(event, "edge", "id").is_some() {
            links.next().is_none_or(|link| unseen.links.contains(link))
        } else {
            false
        };
        if skipped > 0 || gone {
            match event {
                XmlEvent::StartElement { .. } => skipped += 1,
                XmlEvent::EndElement { .. } => skipped -= 1,
                _ => {}
            }
            continue;
        }
        let mut event = event.clone();
        if let XmlEvent::StartElement {
            name, attributes, ..
        } = &mut event
        {
            let id = attributes.iter().find(|a| a.name.local_name == "id");
            let id = id.filter(|_| name.local_name == "node");
            if let Some(title) = id.and_then(|id| titles.get(id.value.as_str())) {
                for label in attributes
                    .iter_mut()
                    .filter(|a| a.name.local_name == "label")
                {
                    label.value = title.clone();
                }
            }
            // Numbered anew: a gap would tell how many links were left out.
            if name.local_name == "edge" {
                for id in attributes.iter_mut().filter(|a| a.name.local_name == "id") {
                    id.value = link_number.to_string();
                }
                link_number += 1;
            }
        }
        if let Some(event) = event.as_writer_event() {
            writer.write(event)?;
        }
    }
    drop(writer);
    Ok(Some((String::from_utf8(out)?, unseen.nodes.len())))
}

fn dot_as_of(text: &str, pages: Option<&Pages>, today: &Today) -> Result<Reduced> {
    const NODE_END: &str = "\"];\n";
    // Each statement as it stands in the text, with its node id or the two of its link. A title may hold any
    // character, a line break too, so a node ends at its closing bracket and not at its line.
    let mut nodes = Vec::new();
    let mut links = Vec::new();
    let mut statements = Vec::new();
    let mut undecidable = Vec::new();
    let unknown = || anyhow!("an unknown line in the stored graph");
    let mut rest = text.strip_prefix("graph G {\n").with_context(unknown)?;
    while rest != "}\n" {
        let (id, after) = rest
            .strip_prefix("  ")
            .and_then(|r| r.split_once(' '))
            .with_context(unknown)?;
        let (length, ends) = if let Some(titled) = after.strip_prefix("[label=\"") {
            let end = titled.find(NODE_END).with_context(unknown)?;
            nodes.push((id, today.dot_title(&titled[..end])));
            if today.dot_title_is_undecidable(&titled[..end]) {
                undecidable.push(id);
            }
            let start = rest.len() - titled.len();
            (start + end + NODE_END.len(), (id, None))
        } else {
            let to = after.strip_prefix("-- ").with_context(unknown)?;
            let (target, _) = to.split_once(' ').with_context(unknown)?;
            links.push((id, target));
            (
                rest.find('\n').with_context(unknown)? + 1,
                (id, Some(target)),
            )
        };
        let numbers = [Some(ends.0), ends.1];
        if numbers
            .iter()
            .flatten()
            .any(|id| id.parse::<u32>().is_err())
        {
            return Err(unknown());
        }
        let (statement, next) = rest.split_at(length);
        statements.push((ends, statement));
        rest = next;
    }
    let unseen = today.unseen(&nodes, &links, pages);
    let mut titles = cut_titles(&nodes, pages, today);
    titles.extend(undecidable.iter().map(|id| (*id, page_name(id, pages))));
    if unseen.is_empty() && titles.is_empty() {
        return Ok(None);
    }
    let kept: String = statements
        .iter()
        .filter(|(ends, _)| match *ends {
            (id, None) => !unseen.nodes.contains(id),
            (source, Some(target)) => !unseen.links.contains(&(source, target)),
        })
        .map(|(ends, statement)| match ends {
            (id, None) => titles.get(id).map_or_else(
                || statement.to_string(),
                |title| format!("  {id} [label=\"{}{NODE_END}", dot_quoted(title)),
            ),
            _ => statement.to_string(),
        })
        .collect();
    Ok(Some((
        format!("graph G {{\n{kept}}}\n"),
        unseen.nodes.len(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::graph_serialization::GraphSerializationService;
    use visionclaw_domain::models::graph_export::ExportRequest;

    const MAKER: Option<&str> = Some("maker");

    fn node(id: u32, name: &str, keys: &[(&str, &str)]) -> Node {
        let mut node = Node::new_with_id(name.into(), Some(id + 1));
        node.id = id;
        node.label = format!("The {name}");
        node.metadata = keys
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        node
    }

    fn page(id: u32, name: &str) -> Node {
        let file = format!("{name}.md");
        node(id, name, &[("source_file", &file), ("public", "true")])
    }

    fn owned(id: u32, name: &str, owner: &str) -> Node {
        let file = format!("{name}.md");
        node(id, name, &[("source_file", &file), ("owner_pubkey", owner)])
    }

    fn graph(nodes: Vec<Node>, links: &[(u32, u32)]) -> GraphData {
        GraphData {
            nodes,
            edges: links.iter().map(|&(a, b)| Edge::new(a, b, 0.5)).collect(),
            ..GraphData::new()
        }
    }

    fn stored(graph: &GraphData, format: ExportFormat, compress: bool) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let request = ExportRequest {
            format,
            compress,
            include_metadata: true,
            ..Default::default()
        };
        let service = GraphSerializationService::new(dir.path().to_path_buf());
        let (_, path) = service.write_export(graph, &request).unwrap();
        std::fs::read(path).unwrap()
    }

    /// A file without a record of its pages, as all were before there was one.
    fn open(bytes: &[u8], format: ExportFormat, today: &GraphData) -> Contents {
        as_of_today(bytes.to_vec(), None, false, &format, today, MAKER, true).unwrap()
    }

    /// A new file of `made`, with the record stored beside it.
    fn open_new(made: &GraphData, format: ExportFormat, today: &GraphData) -> Contents {
        let dir = tempfile::tempdir().unwrap();
        let request = ExportRequest {
            format: format.clone(),
            compress: false,
            ..Default::default()
        };
        let service = GraphSerializationService::new(dir.path().to_path_buf());
        let (_, path) = service.write_export(made, &request).unwrap();
        let pages = read_pages(&path).unwrap();
        assert_eq!(pages.is_none(), format == ExportFormat::Json, "a record");
        let bytes = std::fs::read(&path).unwrap();
        as_of_today(bytes, pages.as_ref(), false, &format, today, MAKER, true).unwrap()
    }

    fn json(contents: &Contents) -> serde_json::Value {
        serde_json::from_slice(&contents.bytes).unwrap()
    }

    fn names(contents: &Contents) -> Vec<String> {
        let nodes = json(contents)["nodes"].as_array().unwrap().clone();
        nodes
            .iter()
            .map(|n| n["metadataId"].as_str().unwrap().to_string())
            .collect()
    }

    /// Stays (0) -> Gone (1), Stays -> Kept (2), Kept -> Hidden (3).
    fn made() -> GraphData {
        let mut nodes = vec![
            page(0, "Stays"),
            page(1, "Gone"),
            page(2, "Kept"),
            page(3, "Hidden"),
        ];
        nodes[0].metadata.insert(
            "definition".into(),
            "Read [[Gone]], [[Hidden|that]] and [[Kept]].".into(),
        );
        nodes[1]
            .metadata
            .insert("definition".into(), "Withdrawn words.".into());
        graph(nodes, &[(0, 1), (0, 2), (2, 3)])
    }

    /// Other numbers than in the file; Hidden is somebody else's private page now.
    fn today() -> GraphData {
        graph(
            vec![
                page(0, "Kept"),
                page(1, "Stays"),
                owned(2, "Hidden", "somebody"),
                page(3, "New"),
            ],
            &[(0, 1), (0, 2)],
        )
    }

    #[test]
    fn a_page_gone_or_hidden_is_left_out_with_its_links_and_its_text() {
        let file = stored(&made(), ExportFormat::Json, false);
        let seen = open(&file, ExportFormat::Json, &today());
        assert_eq!(names(&seen), ["Stays", "Kept"]);
        assert_eq!(seen.left_out, 2);
        let value = json(&seen);
        let edges = value["edges"].as_array().unwrap();
        assert_eq!(edges.len(), 1);
        assert_eq!(
            (&edges[0]["source"], &edges[0]["target"]),
            (&0.into(), &2.into())
        );
        assert_eq!(value["metadata"]["node_count"], 2);
        assert_eq!(value["metadata"]["edge_count"], 1);
        assert!(value["metadata"]["exported_at"].is_string());
        let text = String::from_utf8(seen.bytes).unwrap();
        for word in ["Gone", "Hidden", "Withdrawn"] {
            assert!(!text.contains(word), "{word} in {text}");
        }
        assert!(text.contains("[[Kept]]"));

        for format in [ExportFormat::Gexf, ExportFormat::Dot] {
            let file = stored(&made(), format.clone(), false);
            assert!(String::from_utf8_lossy(&file).contains("Gone"));
            let seen = open(&file, format.clone(), &today());
            assert_eq!(seen.left_out, 2, "{format}");
            let mut left = made();
            left.nodes.retain(|n| n.id == 0 || n.id == 2);
            left.edges.retain(|e| e.source == 0 && e.target == 2);
            // As a fresh file: no gap in the numbers of the edges either.
            let text = String::from_utf8(seen.bytes).unwrap();
            let expected = String::from_utf8(stored(&left, format.clone(), false)).unwrap();
            assert_eq!(text, expected);
            let seen = open_new(&made(), format, &today());
            assert_eq!(String::from_utf8(seen.bytes).unwrap(), expected);
        }
    }

    /// The title of a page need not be its file name, and a link may use either.
    #[test]
    fn a_page_gone_or_hidden_is_not_named_by_its_file_name() {
        let mut made = graph(vec![page(0, "Stays"), page(1, "Ns/Leaf")], &[]);
        made.nodes[1].label = "Lost".into();
        made.nodes[0].metadata.insert(
            "definition".into(),
            "[[Leaf]], [[Leaf|it]], [it](Leaf.md), [[Ns/Unlisted Page|that]], [that](Unlisted%20Page.md).".into(),
        );
        let file = stored(&made, ExportFormat::Json, false);
        // Unlisted Page never was in the file. It has the number that a page in the file has.
        let today = graph(
            vec![page(7, "Stays"), owned(0, "Ns/Unlisted Page", "somebody")],
            &[],
        );
        let seen = open(&file, ExportFormat::Json, &today);
        assert_eq!((names(&seen), seen.left_out), (vec!["Stays".into()], 1));
        let definition = json(&seen)["nodes"][0]["metadata"]["definition"].clone();
        assert_eq!(definition, ", , , , .");
    }

    /// Stays -> Gone, Kept -> Stays, where Gone had the title that the page Twin has today.
    #[test]
    fn a_page_with_the_title_of_a_gone_one_does_not_keep_its_links() {
        let mut made = graph(
            vec![page(0, "Stays"), page(1, "Gone"), page(2, "Kept")],
            &[(0, 1), (2, 0)],
        );
        made.nodes[1].label = "Twins".into();
        let mut today = graph(
            vec![page(0, "Stays"), page(1, "Twin"), page(2, "Kept")],
            &[(0, 2)],
        );
        today.nodes[1].label = "Twins".into();
        for format in [ExportFormat::Gexf, ExportFormat::Dot] {
            let text = |g: &GraphData| String::from_utf8(stored(g, format.clone(), false)).unwrap();
            // Without a record the node stays, for all anybody knows, but not its link.
            let old = open(
                &stored(&made, format.clone(), false),
                format.clone(),
                &today,
            );
            let mut left = made.clone();
            left.edges.remove(0);
            assert_eq!(String::from_utf8(old.bytes).unwrap(), text(&left));
            assert_eq!(old.left_out, 0);
            // The link is there today, so it stays.
            let mut linked = today.clone();
            linked.edges.push(Edge::new(1, 0, 0.5));
            let file = stored(&made, format.clone(), false);
            assert_eq!(open(&file, format.clone(), &linked).bytes, file);
            // With a record the node goes as well, and other links need not be there today.
            let new = open_new(&made, format.clone(), &graph(today.nodes.clone(), &[]));
            left.nodes.remove(1);
            assert_eq!(String::from_utf8(new.bytes).unwrap(), text(&left));
            assert_eq!(new.left_out, 1);
        }
    }

    #[test]
    fn with_a_record_a_renamed_page_and_an_agent_that_left_stay() {
        let agent = node(1, "agent-7", &[("type", "agent"), ("public", "true")]);
        let made = graph(vec![page(0, "Stays"), agent], &[(0, 1)]);
        let mut renamed = page(4, "Stays");
        renamed.label = "Another title".into();
        for format in [ExportFormat::Gexf, ExportFormat::Dot] {
            let seen = open_new(&made, format.clone(), &graph(vec![renamed.clone()], &[]));
            assert_eq!(seen.bytes, stored(&made, format.clone(), false));
            // A node that the record does not have cannot be judged.
            let bytes = stored(&made, format.clone(), false);
            let none = Pages::new();
            let seen = as_of_today(bytes, Some(&none), false, &format, &made, MAKER, true);
            assert_eq!(seen.unwrap().left_out, 2);
        }
    }

    #[test]
    fn a_record_that_cannot_be_read_is_an_error_and_goes_with_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.gexf");
        std::fs::write(&file, "x").unwrap();
        assert!(read_pages(&file).unwrap().is_none());
        std::fs::write(pages_path(&file), "not json").unwrap();
        assert!(read_pages(&file).is_err());
        remove_stored(&file).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_file_with_nothing_to_leave_out_is_given_as_it_is_stored() {
        for format in [
            ExportFormat::Json,
            ExportFormat::Gexf,
            ExportFormat::Dot,
            ExportFormat::Graphml,
            ExportFormat::Csv,
        ] {
            for compressed in [false, true] {
                let file = stored(&made(), format.clone(), compressed);
                let seen = as_of_today(
                    file.clone(),
                    None,
                    compressed,
                    &format,
                    &made(),
                    MAKER,
                    true,
                )
                .unwrap();
                assert_eq!((seen.bytes == file, seen.left_out), (true, 0), "{format}");
            }
        }
    }

    #[test]
    fn a_compressed_file_stays_compressed() {
        let file = stored(&made(), ExportFormat::Json, true);
        let seen =
            as_of_today(file, None, true, &ExportFormat::Json, &today(), MAKER, true).unwrap();
        let mut text = String::new();
        flate2::read::GzDecoder::new(seen.bytes.as_slice())
            .read_to_string(&mut text)
            .unwrap();
        assert!(text.contains("Stays") && !text.contains("Gone"));
    }

    #[test]
    fn the_makers_own_private_page_stays_while_the_maker_sees_it() {
        let file = stored(
            &graph(vec![owned(0, "Mine", "maker")], &[]),
            ExportFormat::Json,
            false,
        );
        let mine = graph(vec![owned(5, "Mine", "maker")], &[]);
        assert_eq!(names(&open(&file, ExportFormat::Json, &mine)), ["Mine"]);
        let taken = graph(vec![owned(5, "Mine", "somebody")], &[]);
        assert!(names(&open(&file, ExportFormat::Json, &taken)).is_empty());
        // A share without a maker shows what everybody sees.
        let nobody =
            as_of_today(file, None, false, &ExportFormat::Json, &mine, None, true).unwrap();
        assert!(names(&nobody).is_empty());
    }

    /// `page`, read from the file with this token.
    fn from_file(id: u32, name: &str, token: &str, definition: &str) -> Node {
        let mut node = page(id, name);
        node.metadata.insert("file_token".into(), token.into());
        node.metadata.insert("definition".into(), definition.into());
        node
    }

    /// Another file has the page's identity today, so what the share says is not public any more.
    #[test]
    fn a_page_that_another_file_took_over_is_left_out() {
        let mut former = from_file(1, "Page", "a", "Former words.");
        former.label = "Former title".into();
        let stays = from_file(0, "Stays", "s", "See [[Page]] and [[Former title]].");
        let made = graph(vec![stays.clone(), former], &[(0, 1)]);
        let successor = from_file(1, "Page", "b", "New words.");
        let today = graph(vec![stays, successor], &[(0, 1)]);
        for format in [ExportFormat::Json, ExportFormat::Gexf, ExportFormat::Dot] {
            let seen = open_new(&made, format.clone(), &today);
            assert_eq!(seen.left_out, 1, "{format}");
            let text = String::from_utf8(seen.bytes).unwrap();
            assert!(!text.contains("Former"), "{format}: {text}");
            assert!(text.contains("Stays"));
        }
        // The same file with other words is the same page.
        let mut edited = made.clone();
        edited.nodes[1] = from_file(1, "Page", "a", "Later words.");
        for format in [ExportFormat::Json, ExportFormat::Gexf, ExportFormat::Dot] {
            assert_eq!(open_new(&made, format, &edited).left_out, 0);
        }
    }

    /// Tokens differ also when a file was renamed, or when the server lost its record of them. Then
    /// a page that says the same is shown.
    #[test]
    fn a_page_with_another_token_and_the_same_words_stays() {
        let pages = |token: &str| {
            vec![
                from_file(0, "Stays", token, "See [[Page]]."),
                from_file(1, "Page", &format!("{token}1"), "Words."),
                from_file(2, "Edited", &format!("{token}2"), "Old words."),
            ]
        };
        let made = graph(pages("a"), &[(0, 1), (1, 0)]);
        let mut now = pages("b");
        now[2] = from_file(2, "Edited", "b2", "New words.");
        now[2].label = "New title".into();
        let today = graph(now, &[(0, 1)]);
        let seen = open_new(&made, ExportFormat::Json, &today);
        assert_eq!(names(&seen), ["Stays", "Page"]);
        assert_eq!(json(&seen)["edges"].as_array().unwrap().len(), 1);
        for format in [ExportFormat::Gexf, ExportFormat::Dot] {
            let seen = open_new(&made, format.clone(), &today);
            assert_eq!(seen.left_out, 1, "{format}");
            let text = String::from_utf8(seen.bytes).unwrap();
            assert!(text.contains("The Page") && !text.contains("The Edited"));
        }
    }

    /// The share was made without the links to a page that is hidden from its maker, and today's page
    /// has them. That is no difference: the tokens are lost, and the share stays whole.
    #[test]
    fn a_page_that_differs_only_by_the_links_cut_from_it_stays() {
        let pages = |token: &str| {
            graph(
                vec![
                    from_file(0, "Stays", token, "See [[Hidden|that]] and [[Kept]]."),
                    from_file(1, "Kept", &format!("{token}1"), "Words."),
                    owned(2, "Hidden", "somebody"),
                ],
                &[(0, 1)],
            )
        };
        let made = subgraph_without(
            &Arc::new(pages("a")),
            |node| node.id != 2,
            withheld_names_ever(),
        );
        let today = pages("b");
        assert_ne!(
            made.nodes[0].metadata["definition"], today.nodes[0].metadata["definition"],
            "a link was cut"
        );
        for format in [ExportFormat::Json, ExportFormat::Gexf, ExportFormat::Dot] {
            let seen = open_new(&made, format.clone(), &today);
            assert_eq!(seen.left_out, 0, "{format}");
            let text = String::from_utf8(seen.bytes).unwrap();
            assert!(text.contains("The Stays") && text.contains("The Kept"));
            assert!(!text.contains("Hidden"), "{format}: {text}");
        }
    }

    /// A share made before nodes had a token cannot say which file it is from. A page stays if it
    /// says nothing that today's page does not say, and so does a link.
    #[test]
    fn without_a_token_only_what_is_said_today_is_shown() {
        let old = |mut node: Node| {
            node.metadata.remove("file_token");
            node
        };
        let same = from_file(0, "Same", "s", "See [[Hidden]], [[Gone]] and [[Kept]].");
        let kept = from_file(1, "Kept", "k", "Kept words.");
        let former = from_file(2, "Page", "a", "Former words.");
        let mut titled = from_file(3, "Titled", "t", "Words.");
        titled.label = "Former title".into();
        let made = graph(
            [same.clone(), kept.clone(), former, titled, page(4, "Gone")]
                .map(old)
                .into(),
            &[(0, 1), (1, 0), (0, 2), (0, 4)],
        );
        let mut today = graph(
            vec![
                kept,
                same,
                from_file(2, "Page", "b", "New words."),
                from_file(3, "Titled", "t", "Words."),
                owned(4, "Hidden", "somebody"),
            ],
            &[(1, 0)],
        );
        // What the update adds to a page is no difference.
        today.nodes[0]
            .metadata
            .insert("aliases".into(), "[]".into());
        let seen = open_new(&made, ExportFormat::Json, &today);
        assert_eq!(names(&seen), ["Same", "Kept"]);
        assert_eq!(seen.left_out, 3);
        let value = json(&seen);
        assert_eq!(value["edges"].as_array().unwrap().len(), 1);
        assert_eq!(value["edges"][0]["source"], 1);
        let text = String::from_utf8(seen.bytes).unwrap();
        for word in ["Former", "Hidden", "Gone"] {
            assert!(!text.contains(word), "{word} in {text}");
        }
    }

    /// The title of a page names another one, which is private now. The slug was made of the title.
    #[test]
    fn a_title_and_its_slug_do_not_name_a_page_that_became_private() {
        let titled = |id, name: &str, title: &str, slug: &str| {
            let mut node = page(id, name);
            node.label = title.into();
            node.metadata.insert("slug".into(), slug.into());
            node
        };
        let nodes = |private: bool| {
            let mut other = titled(2, "Gull", "Operation Gull", "operation-gull");
            if private {
                other.metadata.remove("public");
            }
            vec![
                titled(0, "One", "After [[Operation Gull]]", "after-operation-gull"),
                titled(1, "Two", "[[Operation Gull]]", "operation-gull"),
                titled(3, "Three", "3D Asset", "3-d-asset"),
                other,
            ]
        };
        let today = graph(nodes(true), &[]);
        let whole = graph(nodes(false), &[]);
        // As a share was made that cut the title and not the slug.
        let mut cut = graph(nodes(false), &[]);
        cut.nodes[0].label = "After ".into();
        cut.nodes[1].label = "Two".into();
        let says = |contents: Contents| String::from_utf8(contents.bytes).unwrap();
        for made in [&whole, &cut] {
            let text = says(open_new(made, ExportFormat::Json, &today));
            assert!(!text.to_lowercase().contains("gull"), "{text}");
            assert!(text.contains("3-d-asset"), "its author wrote it: {text}");
        }
        for format in [ExportFormat::Gexf, ExportFormat::Dot] {
            let text = says(open_new(&whole, format, &today));
            assert!(!text.to_lowercase().contains("gull"), "{text}");
            for title in ["After ", "Two", "3D Asset"] {
                assert!(text.contains(&format!("label=\"{title}\"")), "{text}");
            }
        }
        // The other page is not in the file, so every node of it stays.
        let without = graph(whole.nodes[..3].to_vec(), &[]);
        for format in [ExportFormat::Json, ExportFormat::Gexf, ExportFormat::Dot] {
            let contents = open_new(&without, format, &today);
            assert_eq!(contents.left_out, 0);
            let text = says(contents);
            assert!(!text.to_lowercase().contains("gull"), "{text}");
            assert!(
                text.contains("After ") && text.contains("3D Asset"),
                "{text}"
            );
        }
        for format in [ExportFormat::Json, ExportFormat::Gexf, ExportFormat::Dot] {
            let text = says(open_new(&whole, format, &whole));
            assert!(text.contains("After [[Operation Gull]]"), "public: {text}");
        }
    }

    /// The name of the page stands in for a title that was nothing but a link.
    #[test]
    fn a_page_name_with_a_quote_does_not_end_the_label() {
        let mut one = page(0, "Say \"so\" \\ now");
        one.label = "[[Operation Gull]]".into();
        let mut other = page(1, "Gull");
        other.label = "Operation Gull".into();
        other.metadata.remove("public");
        let made = graph(vec![one.clone()], &[]);
        let today = graph(vec![one, other], &[]);
        let dot = open_new(&made, ExportFormat::Dot, &today).bytes;
        let dot = String::from_utf8(dot).unwrap();
        let line = r#"  0 [label="Say \"so\" \\ now"];"#;
        assert_eq!(dot, format!("graph G {{\n{line}\n}}\n"));
        let gexf = open_new(&made, ExportFormat::Gexf, &today).bytes;
        let gexf = String::from_utf8(gexf).unwrap();
        assert!(gexf.contains("Say &quot;so&quot; \\ now"), "{gexf}");
    }

    /// A title with quotes is one string in the file, and is known again, in the first files too.
    #[test]
    fn a_title_with_a_quote_stays_and_does_not_break_the_file() {
        for title in [
            "The \"so called\" plan",
            "C:\\new \\",
            "Two\nlines",
            "\"];\n}\n",
        ] {
            let mut one = page(0, "One");
            one.label = title.into();
            let made = graph(vec![one, page(1, "Gone")], &[]);
            let today = graph(made.nodes[..1].to_vec(), &[]);
            let file = stored(&made, ExportFormat::Dot, false);
            let text = String::from_utf8(file.clone()).unwrap();
            assert_eq!(text.lines().count(), 4, "{text}");
            let seen = open(&file, ExportFormat::Dot, &today);
            assert_eq!(seen.left_out, 1, "{title:?}");
            let line = format!("  0 [label=\"{}\"];", dot_quoted(title));
            let seen = String::from_utf8(seen.bytes).unwrap();
            assert_eq!(seen, format!("graph G {{\n{line}\n}}\n"));
            assert_eq!(dot_unquoted(&dot_quoted(title)), title);
        }
        let first = b"graph G {\n  0 [label=\"The \"so called\" C:\\\\new\"];\n}\n";
        let mut one = page(0, "One");
        one.label = "The \"so called\" C:\\\\new".into();
        let seen = open(first, ExportFormat::Dot, &graph(vec![one], &[]));
        assert_eq!((seen.left_out, seen.bytes.as_slice()), (0, &first[..]));
    }

    /// The author gave the slug, so it says nothing of a title.
    #[test]
    fn a_slug_of_its_own_stays_when_the_title_changes() {
        let mut then = page(0, "Asset");
        then.label = "3D Asset".into();
        then.metadata.insert("slug".into(), "3-d-asset".into());
        let mut now = then.clone();
        now.label = "Asset in 3D".into();
        let made = graph(vec![then], &[]);
        let seen = open_new(&made, ExportFormat::Json, &graph(vec![now], &[]));
        assert_eq!(json(&seen)["nodes"][0]["metadata"]["slug"], "3-d-asset");
    }

    /// The first records had an identity and whether it was a page, and no token.
    #[test]
    fn a_record_without_tokens_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("share.gexf");
        std::fs::write(
            pages_path(&file),
            r#"{"0":["Same",true],"1":["Page",true]}"#,
        )
        .unwrap();
        let pages = read_pages(&file).unwrap().expect("a record");
        assert_eq!(pages["0"], ("Same".to_string(), true, None));

        let mut former = page(1, "Page");
        former.label = "Former title".into();
        let made = graph(vec![page(0, "Same"), former], &[(0, 1)]);
        let today = graph(
            vec![
                from_file(0, "Same", "s", "Words."),
                from_file(1, "Page", "b", "New words."),
            ],
            &[(0, 1)],
        );
        for format in [ExportFormat::Gexf, ExportFormat::Dot] {
            let bytes = stored(&made, format.clone(), false);
            let seen =
                as_of_today(bytes, Some(&pages), false, &format, &today, MAKER, true).unwrap();
            assert_eq!(seen.left_out, 1, "{format}");
            let text = String::from_utf8(seen.bytes).unwrap();
            assert!(
                text.contains("The Same") && !text.contains("Former"),
                "{text}"
            );
        }
    }

    #[test]
    fn nodes_that_never_were_pages_stay() {
        let agent = node(
            1,
            "agent-7",
            &[("type", "agent"), ("owner_pubkey", "maker")],
        );
        let class = node(2, "urn:t:Runtime", &[("type", "owl_class")]);
        let hidden = node(3, "agent-8", &[("type", "agent")]);
        let made = graph(
            vec![page(0, "Gone"), agent, class, hidden.clone()],
            &[(1, 2)],
        );
        let file = stored(&made, ExportFormat::Json, false);
        // The agent has left and the class is not in the graph; agent-8 is there and hidden.
        let seen = open(&file, ExportFormat::Json, &graph(vec![hidden], &[]));
        assert_eq!(names(&seen), ["agent-7", "urn:t:Runtime"]);
        assert_eq!(json(&seen)["edges"].as_array().unwrap().len(), 1);
    }

    /// A link to a withdrawn page can leave a node with its name and none of its text.
    #[test]
    fn a_node_that_is_no_page_does_not_stand_in_for_one() {
        let file = stored(
            &graph(vec![page(0, "Gone")], &[]),
            ExportFormat::Json,
            false,
        );
        let stub = node(0, "Gone", &[("type", "linked_page"), ("public", "true")]);
        let seen = open(&file, ExportFormat::Json, &graph(vec![stub], &[]));
        assert!(names(&seen).is_empty());
    }

    #[test]
    fn of_two_nodes_with_one_title_neither_is_guessed() {
        let mut twin = page(1, "Other");
        twin.label = "The Same".into();
        let made = graph(vec![page(0, "Same"), twin], &[]);
        for format in [ExportFormat::Gexf, ExportFormat::Dot] {
            let file = stored(&made, format.clone(), false);
            assert_eq!(open(&file, format.clone(), &made).left_out, 0);
            let one = graph(vec![page(0, "Same")], &[]);
            assert_eq!(open(&file, format, &one).left_out, 2);
        }
    }

    #[test]
    fn a_file_that_cannot_be_read_is_not_shown() {
        let mut odd = page(0, "Gone");
        odd.label = "One\n  1 -- 2 [weight=1];\nline".into();
        let with = |label: &str| {
            let mut odd = odd.clone();
            odd.label = label.into();
            stored(&graph(vec![odd], &[]), ExportFormat::Dot, false)
        };
        // A title over several lines is one node, also in the first files, which did not quote.
        let first =
            |label: &str| format!("graph G {{\n  0 [label=\"{label}\"];\n}}\n").into_bytes();
        for file in [
            with(&odd.label),
            first(&odd.label),
            with("One\"];\nWithdrawn"),
        ] {
            let seen = open(&file, ExportFormat::Dot, &today());
            assert_eq!(seen.bytes, b"graph G {\n}\n");
        }
        // One that ends the node early leaves a line nobody can explain.
        let broken = first("One\"];\nWithdrawn");
        for (format, bytes) in [
            (ExportFormat::Dot, broken.as_slice()),
            (ExportFormat::Json, b"not json"),
            (ExportFormat::Json, b"{\"graph\": []}"),
            (ExportFormat::Gexf, b"<gexf><nodes><node id=\"1\"/>"),
        ] {
            let seen = as_of_today(bytes.to_vec(), None, false, &format, &today(), MAKER, true);
            assert!(seen.is_err(), "{format}");
        }
    }

    /// The definition of the one node that stays, after the other page has gone.
    fn definition_after(definition: &str, gone: Node) -> String {
        let mut stays = page(0, "Stays");
        stays
            .metadata
            .insert("definition".into(), definition.into());
        let file = stored(
            &graph(vec![stays, gone], &[(0, 1)]),
            ExportFormat::Json,
            false,
        );
        let seen = open(
            &file,
            ExportFormat::Json,
            &graph(vec![page(0, "Stays")], &[]),
        );
        json(&seen)["nodes"][0]["metadata"]["definition"]
            .as_str()
            .unwrap()
            .to_string()
    }

    #[test]
    fn a_link_by_the_file_name_of_a_gone_page_with_a_title_goes() {
        let mut gone = page(1, "Projects/Secret Plan");
        gone.label = "Operation Gull".into();
        let left = definition_after("A [[Secret Plan]] and [[secret plan|the plan]].", gone);
        assert!(!left.to_lowercase().contains("secret plan"), "{left}");
    }

    #[test]
    fn a_markdown_link_written_with_an_encoded_space_or_brackets_goes() {
        for link in [
            "[p](Secret%20Plan.md)",
            "[p](<Secret Plan.md>)",
            "[p](secret%20plan)",
        ] {
            let left = definition_after(&format!("See {link}."), page(1, "Secret Plan"));
            assert!(!left.to_lowercase().contains("secret"), "{link}: {left}");
        }
    }

    #[test]
    fn a_namesake_does_not_keep_the_links_of_a_gone_page() {
        let mut gone = page(1, "Old");
        gone.label = "Notes".into();
        let made = graph(vec![page(0, "Payroll"), gone], &[(1, 0)]);
        let mut other = page(3, "New");
        other.label = "Notes".into();
        let today = graph(vec![page(0, "Payroll"), other], &[]);
        for (format, link) in [
            (ExportFormat::Gexf, "source=\"1\""),
            (ExportFormat::Dot, "1 -- 0"),
        ] {
            let file = stored(&made, format.clone(), false);
            let text = String::from_utf8(open(&file, format, &today).bytes).unwrap();
            assert!(!text.contains(link), "{text}");
        }
    }

    #[test]
    fn the_edge_numbers_do_not_say_how_many_links_were_taken_out() {
        let made = graph(
            vec![page(0, "A"), page(1, "Gone"), page(2, "B")],
            &[(0, 1), (0, 2)],
        );
        let file = stored(&made, ExportFormat::Gexf, false);
        let today = graph(vec![page(0, "A"), page(2, "B")], &[(0, 2)]);
        let text = String::from_utf8(open(&file, ExportFormat::Gexf, &today).bytes).unwrap();
        assert!(text.contains("edge id=\"0\""), "{text}");
    }
}
