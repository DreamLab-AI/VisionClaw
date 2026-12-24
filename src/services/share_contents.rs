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
use visionclaw_domain::models::graph_export::ExportFormat;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::utils::visibility_filter::{node_is_visible, subgraph_without};
use visionclaw_domain::utils::withheld_names::withheld_names_ever;

/// A stored file as it may be shown today.
#[derive(Debug)]
pub struct Contents {
    pub bytes: Vec<u8>,
    /// How many nodes were left out.
    pub left_out: usize,
}

/// Which page each node of a stored GEXF or DOT file was, by its number in the file: the identity,
/// and whether a corpus page was behind it. Those formats have no place for it, so it lies beside
/// the file ([`pages_path`]) and is never given out.
pub type Pages = HashMap<String, (String, bool)>;

/// The record to store with a file of `graph`; `None` for a format that needs none.
pub fn pages_of(graph: &GraphData, format: &ExportFormat) -> Option<Pages> {
    let entry = |n: &Node| (n.id.to_string(), (n.metadata_id.clone(), is_page(n)));
    matches!(format, ExportFormat::Gexf | ExportFormat::Dot)
        .then(|| graph.nodes.iter().map(entry).collect())
}

/// Where the record of the stored file `file` lies.
pub fn pages_path(file: &Path) -> PathBuf {
    let mut path = file.as_os_str().to_owned();
    path.push(".pages.json");
    path.into()
}

/// The record of the stored file `file`; `None` for a file made before there were any.
pub fn read_pages(file: &Path) -> Result<Option<Pages>> {
    match std::fs::read(pages_path(file)) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Delete a stored file with its record.
pub fn remove_stored(file: &Path) -> std::io::Result<()> {
    let record = match std::fs::remove_file(pages_path(file)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    };
    std::fs::remove_file(file).and(record)
}

/// The stored file `bytes` without the pages that `maker` could not see in `today`, the whole
/// present graph. The same bytes if nothing is left out. An error means that the file must not be
/// shown: it could not be read, so nobody knows what it holds.
///
/// JSON holds whole nodes and is judged by page identity, and so are GEXF and DOT if `pages` was
/// recorded with them. Without it they name a node only by its title: every node is left out whose
/// title the maker does not see today, and every link unless the maker sees one between two nodes
/// of these titles. GraphML and CSV hold node numbers and weights, which name no page, and stay as
/// they are.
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
    /// The nodes by identity, with whether the maker sees them.
    nodes: HashMap<&'a str, Vec<(&'a Node, bool)>>,
    /// How many nodes of each title the maker sees.
    titles: HashMap<&'a str, usize>,
    /// The titles at the ends of the links the maker sees, both ways round.
    links: HashSet<(&'a str, &'a str)>,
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
            nodes,
            titles,
            links,
        }
    }

    /// A page stays while a page of that identity is seen. A node that never was a page (an agent,
    /// a class without one) stays unless it is there and hidden: it has nothing to be withdrawn.
    fn keeps(&self, identity: &str, was_page: bool) -> bool {
        let same = self.nodes.get(identity);
        if was_page {
            same.is_some_and(|same| same.iter().any(|(now, seen)| *seen && is_page(now)))
        } else {
            same.is_none_or(|same| same.iter().any(|(_, seen)| *seen))
        }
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
            let gone = |id: &str| {
                // A node without an entry cannot be judged.
                pages
                    .get(id)
                    .is_none_or(|(identity, was_page)| !self.keeps(identity, *was_page))
            };
            let nodes: HashSet<&str> = nodes
                .iter()
                .map(|(id, _)| *id)
                .filter(|id| gone(id))
                .collect();
            let gone = |(a, b): &&(&str, &str)| nodes.contains(a) || nodes.contains(b);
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
    let hidden = today
        .hidden()
        .filter(|n| !today.keeps(&n.metadata_id, is_page(n)));
    stored.nodes.extend(numbers.zip(hidden).map(|(id, node)| {
        let mut node = node.clone();
        node.id = id;
        node
    }));
    let kept = subgraph_without(
        &Arc::new(stored),
        |node| today.keeps(&node.metadata_id, is_page(node)),
        withheld_names_ever(),
    );
    // No node is gone or changed, so no link is gone.
    if serde_json::to_value(&kept.nodes)? == before {
        return Ok(None);
    }
    file.insert("nodes".into(), serde_json::to_value(&kept.nodes)?);
    file.insert("edges".into(), serde_json::to_value(&kept.edges)?);
    if let Some(metadata) = file.get_mut("metadata").and_then(|m| m.as_object_mut()) {
        metadata.insert("node_count".into(), kept.nodes.len().into());
        metadata.insert("edge_count".into(), kept.edges.len().into());
    }
    let text = crate::utils::json::to_json_pretty(&file)?;
    Ok(Some((text, held - kept.nodes.len())))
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
    if unseen.is_empty() {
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
    let unknown = || anyhow!("an unknown line in the stored graph");
    let mut rest = text.strip_prefix("graph G {\n").with_context(unknown)?;
    while rest != "}\n" {
        let (id, after) = rest
            .strip_prefix("  ")
            .and_then(|r| r.split_once(' '))
            .with_context(unknown)?;
        let (length, ends) = if let Some(titled) = after.strip_prefix("[label=\"") {
            let end = titled.find(NODE_END).with_context(unknown)?;
            nodes.push((id, titled[..end].to_string()));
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
    if unseen.is_empty() {
        return Ok(None);
    }
    let kept: String = statements
        .iter()
        .filter(|(ends, _)| match *ends {
            (id, None) => !unseen.nodes.contains(id),
            (source, Some(target)) => !unseen.links.contains(&(source, target)),
        })
        .map(|(_, statement)| *statement)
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
        let pages = read_pages(&path).unwrap().expect("a record");
        let bytes = std::fs::read(&path).unwrap();
        as_of_today(bytes, Some(&pages), false, &format, today, MAKER, true).unwrap()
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
        // A title over several lines is one node.
        let seen = open(&with(&odd.label), ExportFormat::Dot, &today());
        assert_eq!(seen.bytes, b"graph G {\n}\n");
        // One that ends the node early leaves a line nobody can explain.
        let broken = with("One\"];\nWithdrawn");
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
