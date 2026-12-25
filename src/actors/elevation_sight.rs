//! What the elevation actor may name. Its cases go to the forum relay and its drafts to the
//! corpus, so both are made only of what everybody may see: the rule of
//! [`node_is_visible`] for a reader without a key, whatever the server's own filter is set to.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::utils::visibility_filter::{
    node_is_visible, subgraph_without, HiddenLinks, OWNER_PUBKEY_METADATA_KEY,
};
use visionclaw_domain::utils::withheld_names::{withheld_names, WithheldNames};

use super::elevation_actor::{canonical_name, slugify, FrontierCandidate};
use crate::adapters::sqlite_enrichment_repository::EnrichmentProposal;
use crate::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use crate::uri::ngm;

/// Body key of a stored case that was made by this rule. A case without it is older.
pub(crate) const SEEN_BY: &str = "seen_by";
pub(crate) const EVERYBODY: &str = "everybody";

/// The domain of a draft that no page gives one.
pub(crate) const DEFAULT_DOMAIN: &str = "infrastructure";

/// A graph as everybody may see it.
pub struct Everybody {
    /// The visible nodes, their texts without links to other pages.
    view: Arc<GraphData>,
    /// Classes that no page describes, with the visible nodes that point at them.
    frontier: Vec<FrontierCandidate>,
    /// Which names are of pages not everybody may see; `None` if there are no such pages.
    links: Option<HiddenLinks>,
}

/// A class that is referred to but has no page.
fn is_unwritten(n: &Node) -> bool {
    n.node_type.as_deref() == Some("owl_class")
        && !n.metadata.contains_key("source_file")
        && !n.label.trim().is_empty()
}

impl Everybody {
    /// The stored graph by the record of unpublished pages the server holds now.
    pub(crate) async fn load(kg: &dyn KnowledgeGraphRepository) -> Result<Self, String> {
        let graph = kg.load_graph().await;
        let graph = graph.map_err(|e| format!("load_graph failed: {e}"))?;
        Self::of(&graph, withheld_names())
            .ok_or_else(|| "the record of unpublished pages is not complete".to_string())
    }

    /// `None` without a complete record of the unpublished pages: then no name can be judged.
    pub fn of(graph: &Arc<GraphData>, withheld: Arc<WithheldNames>) -> Option<Self> {
        if !withheld.is_complete() {
            return None;
        }
        let everybody = |n: &Node| node_is_visible(n, None);
        let view = subgraph_without(graph, everybody, withheld.clone());
        // An unwritten class is not a page: its own node does not make its name a hidden one.
        let pages = GraphData {
            nodes: graph
                .nodes
                .iter()
                .filter(|n| everybody(n) || !is_unwritten(n))
                .cloned()
                .collect(),
            metadata: graph.metadata.clone(),
            ..Default::default()
        };
        let mut sight = Self {
            view,
            frontier: Vec::new(),
            links: HiddenLinks::for_caller_without(&pages, None, true, withheld),
        };
        sight.frontier = sight.unwritten_classes(graph);
        Some(sight)
    }

    /// The unwritten classes of `graph` that a visible node points at.
    fn unwritten_classes(&self, graph: &GraphData) -> Vec<FrontierCandidate> {
        let visible: HashMap<u32, &Node> = self.view.nodes.iter().map(|n| (n.id, n)).collect();
        let mut neighbours: HashMap<u32, Vec<&Node>> = HashMap::new();
        for e in graph.edges.iter().filter(|e| e.source != e.target) {
            for (at, other) in [(e.source, e.target), (e.target, e.source)] {
                if let Some(node) = visible.get(&other) {
                    neighbours.entry(at).or_default().push(node);
                }
            }
        }
        let unwritten = graph.nodes.iter().filter(|n| is_unwritten(n));
        unwritten
            .filter(|n| {
                node_is_visible(n, None) || !n.metadata.contains_key(OWNER_PUBKEY_METADATA_KEY)
            })
            .filter(|n| self.may_name(&n.label, n.owl_class_iri.as_deref()))
            .filter_map(|n| Some(candidate(n, neighbours.get(&n.id)?)))
            .collect()
    }

    /// Whether a class called `label` can be named to everybody: neither the name nor the IRI
    /// made of it is that of a page they may not see.
    pub fn may_name(&self, label: &str, iri: Option<&str>) -> bool {
        let Some(links) = &self.links else {
            return true;
        };
        let link = format!("[[{label}]]");
        let slug = slugify(&canonical_name(label));
        let mut slugs = [Some(slug.as_str()), ngm::parse_class_iri(label)]
            .into_iter()
            .chain([iri.and_then(ngm::parse_class_iri)])
            .flatten();
        links.cut(label) == label && links.cut(&link) == link && !slugs.any(|s| links.hides_slug(s))
    }

    pub fn frontier(&self) -> &[FrontierCandidate] {
        &self.frontier
    }

    /// The names speech is matched with.
    pub(crate) fn labels(&self) -> impl Iterator<Item = &str> {
        let kind = |n: &&Node| matches!(n.node_type.as_deref(), Some("owl_class") | Some("page"));
        let pages = self.view.nodes.iter().filter(kind);
        let classes = self.frontier.iter().map(|c| c.label.as_str());
        pages.map(|n| n.label.as_str()).chain(classes)
    }

    /// Whether a stored case may be sent, or its draft applied, now: it was made by this rule,
    /// and what it names is still for everybody.
    pub(crate) fn may_send(&self, case: &EnrichmentProposal) -> bool {
        let body = |key: &str| case.proposal_json.get(key).and_then(|v| v.as_str());
        let (Some(label), Some(draft)) = (body("label"), body("content")) else {
            return false;
        };
        let rules = visionclaw_domain::vault::Rules::PublicFlag;
        let page = visionclaw_domain::vault::parse(draft, rules);
        let domains: HashSet<&str> = self.view.nodes.iter().filter_map(domain_of).collect();
        let known = |d: &String| d == DEFAULT_DOMAIN || domains.contains(d.as_str());
        body(SEEN_BY) == Some(EVERYBODY)
            && self.may_name(label, case.source_iri.as_deref())
            && self.links.as_ref().is_none_or(|l| l.cut(draft) == draft)
            && page.extra.get("domain").is_none_or(known)
    }
}

fn domain_of(node: &Node) -> Option<&str> {
    let domain = node.metadata.get("source_domain")?.as_str();
    (!domain.trim().is_empty()).then_some(domain)
}

/// `referenced_by` carries up to 8 labels for the case panel; the domain is the one most of the
/// neighbours have.
fn candidate(class: &Node, neighbours: &[&Node]) -> FrontierCandidate {
    let mut domains: HashMap<&str, usize> = HashMap::new();
    for domain in neighbours.iter().take(64).filter_map(|n| domain_of(n)) {
        *domains.entry(domain).or_insert(0) += 1;
    }
    let most = domains.into_iter().max_by_key(|(_, votes)| *votes);
    let labels = neighbours.iter().take(64).map(|n| n.label.clone());
    FrontierCandidate {
        label: class.label.clone(),
        degree: neighbours.len(),
        domain: most.map_or(DEFAULT_DOMAIN, |(domain, _)| domain).into(),
        referenced_by: labels.filter(|l| !l.trim().is_empty()).take(8).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use visionclaw_domain::models::edge::Edge;
    use visionclaw_domain::utils::withheld_names::WithheldPage;

    fn node(id: u32, label: &str, kind: &str, more: &[(&str, &str)]) -> Node {
        let mut n = Node::new_with_id(label.into(), Some(id));
        n.label = label.into();
        n.node_type = Some(kind.into());
        for (key, value) in more {
            n.metadata.insert((*key).into(), (*value).into());
        }
        n
    }

    fn page(id: u32, label: &str, public: &str, domain: &str) -> Node {
        let file = format!("knowledge/{label}.md");
        let more = [
            ("source_file", file.as_str()),
            ("public", public),
            ("source_domain", domain),
        ];
        node(id, label, "page", &more)
    }

    /// `Tide Table` is pointed at by two public and three private pages, `Lone Class` by a
    /// private one only.
    fn graph() -> GraphData {
        let mut g = GraphData::new();
        g.nodes = vec![
            page(1, "Harbour", "true", "ports"),
            page(2, "Quay", "true", "ports"),
            page(3, "Qzplan", "false", "qzdomain"),
            page(4, "Qzsecond", "false", "qzdomain"),
            page(5, "Qzthird", "false", "qzdomain"),
            node(10, "Tide Table", "owl_class", &[]),
            node(11, "Lone Class", "owl_class", &[]),
        ];
        let edges = [(3, 10), (4, 10), (5, 10), (1, 10), (10, 2), (3, 11)];
        g.edges = edges.map(|(a, b)| Edge::new(a, b, 1.0)).into();
        g
    }

    fn sight(graph: GraphData, withheld: &[&str]) -> Everybody {
        let pages: Vec<WithheldPage> = withheld
            .iter()
            .map(|name| WithheldPage {
                path: format!("working/{name}.md"),
                ..Default::default()
            })
            .collect();
        Everybody::of(&Arc::new(graph), Arc::new(WithheldNames::complete(&pages))).unwrap()
    }

    #[test]
    fn neighbours_domains_and_counts_are_of_visible_nodes() {
        let sight = sight(graph(), &[]);
        let [c] = sight.frontier() else {
            panic!("{:?}", sight.frontier());
        };
        assert_eq!((c.label.as_str(), c.degree), ("Tide Table", 2));
        assert_eq!(c.domain, "ports");
        assert_eq!(c.referenced_by, ["Harbour", "Quay"]);
        let labels: Vec<&str> = sight.labels().collect();
        assert_eq!(labels, ["Harbour", "Quay", "Tide Table"]);
    }

    #[test]
    fn a_class_called_like_an_unpublished_page_is_skipped() {
        assert!(sight(graph(), &["Tide Table"]).frontier().is_empty());
        let mut g = graph();
        g.nodes[5].label = "urn:ngm:class:tide-table".into();
        assert_eq!(sight(g.clone(), &[]).frontier().len(), 1);
        assert!(sight(g, &["Tide Table"]).frontier().is_empty());
        let mut g = graph();
        g.nodes[5]
            .metadata
            .insert("owner_pubkey".into(), "ada".into());
        assert!(sight(g, &[]).frontier().is_empty());
    }

    #[test]
    fn a_visible_title_is_used_without_its_links() {
        let mut g = graph();
        g.nodes[0].label = "Harbour [[Qzplan]]".into();
        g.nodes[1]
            .metadata
            .insert("source_domain".into(), "[[Qzplan]]".into());
        g.nodes[0]
            .metadata
            .insert("source_domain".into(), "[[Qzplan]]".into());
        let sight = sight(g, &[]);
        let c = format!("{:?}", sight.frontier());
        assert!(c.contains("Harbour") && !c.contains("Qz"), "{c}");
        assert_eq!(sight.frontier()[0].domain, DEFAULT_DOMAIN);
    }

    #[test]
    fn without_a_complete_record_there_is_no_view() {
        let g = Arc::new(graph());
        assert!(Everybody::of(&g, Arc::new(WithheldNames::unknown())).is_none());
        assert!(Everybody::of(&g, Arc::new(WithheldNames::incomplete([]))).is_none());
    }

    #[test]
    fn a_stored_case_is_judged_by_the_graph_of_now() {
        let (_, draft) =
            super::super::elevation_actor::draft_class_page(&sight(graph(), &[]).frontier()[0]);
        let case = |key: &str, value: Option<&str>| {
            let mut body = serde_json::json!({
                "label": "Tide Table", "content": draft, SEEN_BY: EVERYBODY,
            });
            match value {
                Some(value) => body[key] = value.into(),
                None => drop(body.as_object_mut().unwrap().remove(key)),
            }
            EnrichmentProposal {
                case_id: "vc-elev-tide-table".into(),
                category: None,
                source_iri: Some("urn:ngm:class:tide-table".into()),
                proposal_json: body,
                status: "pending".into(),
                created_at: 0,
                updated_at: 0,
            }
        };
        let made = case("label", Some("Tide Table"));
        let now = sight(graph(), &[]);
        assert!(now.may_send(&made));
        // Made before the rule, or without what is judged.
        for key in [SEEN_BY, "content", "label"] {
            assert!(!now.may_send(&case(key, None)), "{key}");
        }
        assert!(!now.may_send(&case("label", Some("Qzplan"))));
        let other = draft.replace("domain: ports", "domain: qzdomain");
        assert_ne!(other, draft);
        assert!(!now.may_send(&case("content", Some(&other))));
        // The name, or a page it refers to, was withdrawn since.
        assert!(!sight(graph(), &["Tide Table"]).may_send(&made));
        let mut g = graph();
        g.nodes[1].metadata.insert("public".into(), "false".into());
        assert!(!sight(g, &[]).may_send(&made));
    }
}
