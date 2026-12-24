//! What a stored share or export may still show when it is opened.
//!
//! The file is the maker's view of the day it was made (ADR-060). It is never rewritten. When it
//! is opened, the pages that are gone, or that its maker could not see any more, are left out,
//! with their links and the mentions of their names (ADR-2269).

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::sync::Arc;

use anyhow::{anyhow, bail, Context, Result};
use visionclaw_domain::models::edge::Edge;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::graph_export::ExportFormat;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::utils::visibility_filter::{node_is_visible, subgraph_where};

/// A stored file as it may be shown today.
#[derive(Debug)]
pub struct Contents {
    pub bytes: Vec<u8>,
    /// How many nodes were left out.
    pub left_out: usize,
}

/// The stored file `bytes` without the pages that `maker` could not see in `today`, the whole
/// present graph. The same bytes if nothing is left out. An error means that the file must not be
/// shown: it could not be read, so nobody knows what it holds.
///
/// JSON holds whole nodes and is judged by page identity. GEXF and DOT name a node only by its
/// title, so there every node is left out whose title the maker does not see today. GraphML and
/// CSV hold node numbers and weights, which name no page, and stay as they are.
pub fn as_of_today(
    bytes: Vec<u8>,
    compressed: bool,
    format: &ExportFormat,
    today: &GraphData,
    maker: Option<&str>,
    filter_on: bool,
) -> Result<Contents> {
    let reduce: fn(&str, &Today) -> Result<Reduced> = match format {
        ExportFormat::Json => json_as_of,
        ExportFormat::Gexf => gexf_as_of,
        ExportFormat::Dot => dot_as_of,
        ExportFormat::Graphml | ExportFormat::Csv => return Ok(Contents { bytes, left_out: 0 }),
    };
    let text = if compressed {
        let mut text = String::new();
        flate2::read::GzDecoder::new(bytes.as_slice()).read_to_string(&mut text)?;
        text
    } else {
        std::str::from_utf8(&bytes)?.to_string()
    };
    let Some((text, left_out)) = reduce(&text, &Today::new(today, maker, filter_on))? else {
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

/// The present nodes by identity, with whether the maker sees them, and the titles they see.
struct Today<'a> {
    nodes: HashMap<&'a str, Vec<(&'a Node, bool)>>,
    titles: HashMap<&'a str, usize>,
}

impl<'a> Today<'a> {
    fn new(graph: &'a GraphData, maker: Option<&str>, filter_on: bool) -> Self {
        let mut nodes: HashMap<&str, Vec<_>> = HashMap::new();
        let mut titles = HashMap::new();
        for node in &graph.nodes {
            let seen = !filter_on || node_is_visible(node, maker);
            nodes
                .entry(node.metadata_id.as_str())
                .or_default()
                .push((node, seen));
            if seen {
                *titles.entry(node.label.as_str()).or_default() += 1;
            }
        }
        Self { nodes, titles }
    }

    /// A page stays while a page of that identity is seen. A node that never was a page (an agent,
    /// a class without one) stays unless it is there and hidden: it has nothing to be withdrawn.
    fn keeps(&self, node: &Node) -> bool {
        let same = self.nodes.get(node.metadata_id.as_str());
        if is_page(node) {
            same.is_some_and(|same| same.iter().any(|(now, seen)| *seen && is_page(now)))
        } else {
            same.is_none_or(|same| same.iter().any(|(_, seen)| *seen))
        }
    }

    /// The ids among `(id, title)` that must go. Titles are not unique: if the file has more nodes
    /// of one title than the maker sees today, nobody can say which of them is gone.
    fn unseen<'t>(&self, nodes: &[(&'t str, String)]) -> HashSet<&'t str> {
        let mut held: HashMap<&str, usize> = HashMap::new();
        for (_, title) in nodes {
            *held.entry(title).or_default() += 1;
        }
        nodes
            .iter()
            .filter(|(_, title)| {
                held[title.as_str()] > self.titles.get(title.as_str()).copied().unwrap_or(0)
            })
            .map(|(id, _)| *id)
            .collect()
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
    let stored = Arc::new(GraphData {
        nodes,
        edges,
        ..GraphData::new()
    });
    let kept = subgraph_where(&stored, |node| today.keeps(node));
    if Arc::ptr_eq(&stored, &kept) {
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

fn gexf_as_of(text: &str, today: &Today) -> Result<Reduced> {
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
    let ids: Vec<String> = events
        .iter()
        .filter_map(|e| attribute(e, "node", "id"))
        .collect::<Result<_>>()?;
    let titles: Vec<String> = events
        .iter()
        .filter_map(|e| attribute(e, "node", "label"))
        .collect::<Result<_>>()?;
    let nodes: Vec<(&str, String)> = ids.iter().map(String::as_str).zip(titles).collect();
    let unseen = today.unseen(&nodes);
    if unseen.is_empty() {
        return Ok(None);
    }

    let mut out = Vec::new();
    let mut writer = xml::writer::EmitterConfig::new()
        .perform_indent(true)
        .create_writer(&mut out);
    // How deep the reader is inside an element that is left out.
    let mut skipped = 0usize;
    for event in &events {
        let ends: Vec<String> = [("node", "id"), ("edge", "source"), ("edge", "target")]
            .iter()
            .filter_map(|(element, key)| attribute(event, element, key))
            .collect::<Result<_>>()?;
        if skipped > 0 || ends.iter().any(|id| unseen.contains(id.as_str())) {
            match event {
                XmlEvent::StartElement { .. } => skipped += 1,
                XmlEvent::EndElement { .. } => skipped -= 1,
                _ => {}
            }
        } else if let Some(event) = event.as_writer_event() {
            writer.write(event)?;
        }
    }
    drop(writer);
    Ok(Some((String::from_utf8(out)?, unseen.len())))
}

fn dot_as_of(text: &str, today: &Today) -> Result<Reduced> {
    const NODE_END: &str = "\"];\n";
    // Each statement as it stands in the text, with the node ids it needs. A title may hold any
    // character, a line break too, so a node ends at its closing bracket and not at its line.
    let mut nodes = Vec::new();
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
            (start + end + NODE_END.len(), [id, id])
        } else {
            let to = after.strip_prefix("-- ").with_context(unknown)?;
            let (target, _) = to.split_once(' ').with_context(unknown)?;
            (rest.find('\n').with_context(unknown)? + 1, [id, target])
        };
        if ends.iter().any(|id| id.parse::<u32>().is_err()) {
            return Err(unknown());
        }
        let (statement, next) = rest.split_at(length);
        statements.push((ends, statement));
        rest = next;
    }
    let unseen = today.unseen(&nodes);
    if unseen.is_empty() {
        return Ok(None);
    }
    let kept: String = statements
        .iter()
        .filter(|(ends, _)| !ends.iter().any(|id| unseen.contains(id)))
        .map(|(_, statement)| *statement)
        .collect();
    Ok(Some((format!("graph G {{\n{kept}}}\n"), unseen.len())))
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

    fn open(bytes: &[u8], format: ExportFormat, today: &GraphData) -> Contents {
        as_of_today(bytes.to_vec(), false, &format, today, MAKER, true).unwrap()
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
            &[],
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
            let text = String::from_utf8(seen.bytes).unwrap();
            // An edge of a GEXF file keeps the number it had.
            let expected = String::from_utf8(stored(&left, format, false)).unwrap();
            assert_eq!(text, expected.replace("edge id=\"0\"", "edge id=\"1\""));
        }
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
                let seen =
                    as_of_today(file.clone(), compressed, &format, &made(), MAKER, true).unwrap();
                assert_eq!((seen.bytes == file, seen.left_out), (true, 0), "{format}");
            }
        }
    }

    #[test]
    fn a_compressed_file_stays_compressed() {
        let file = stored(&made(), ExportFormat::Json, true);
        let seen = as_of_today(file, true, &ExportFormat::Json, &today(), MAKER, true).unwrap();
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
        let nobody = as_of_today(file, false, &ExportFormat::Json, &mine, None, true).unwrap();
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
            let seen = as_of_today(bytes.to_vec(), false, &format, &today(), MAKER, true);
            assert!(seen.is_err(), "{format}");
        }
    }
}
