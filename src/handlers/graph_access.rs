//! The current graph for request handlers, read through the registered
//! [`GraphServiceSupervisor`] address.
//!
//! Several handlers used to extract `web::Data<Addr<GraphStateActor>>` or
//! `web::Data<Arc<RwLock<GraphData>>>`, neither of which `main.rs` registers,
//! so Actix refused every request on those routes with a 500 before the
//! handler ran (estate register ER-25). The supervisor is registered and
//! forwards `GetGraphData` to the graph state actor it owns.

use actix::Addr;
use std::collections::HashSet;
use std::future::Future;
use std::sync::{Arc, OnceLock};

use crate::actors::graph_service_supervisor::GraphServiceSupervisor;
use crate::actors::messages::GetGraphData;
pub use crate::utils::visible_ids::VisibleIds;
use visionclaw_domain::models::edge::Edge;
use visionclaw_domain::models::graph::GraphData;

/// The part of `graph` the caller may see: the ADR-060 policy the `/wss` `initialGraphLoad`
/// applies (`visionclaw_domain::utils::visibility_filter::visible_subgraph`), under the same
/// `PUBKEY_VISIBILITY_FILTER` flag. Every handler that returns node identities passes its graph
/// through this first. `OptionalAuth` yields `None` for a bad or absent credential, so such a
/// caller reads as anonymous (fail closed).
pub fn caller_view(
    graph: &Arc<GraphData>,
    caller: &crate::settings::OptionalAuth,
) -> Arc<GraphData> {
    caller_view_for(graph, caller_pubkey(caller))
}

/// The caller's pubkey, `None` for an anonymous (or badly credentialed) caller.
pub fn caller_pubkey(caller: &crate::settings::OptionalAuth) -> Option<&str> {
    caller.0.as_ref().map(|u| u.pubkey.as_str())
}

/// [`caller_view`] for a caller known only by pubkey (`None` is anonymous).
pub fn caller_view_for(graph: &Arc<GraphData>, pubkey: Option<&str>) -> Arc<GraphData> {
    visionclaw_domain::utils::visibility_filter::visible_subgraph(
        graph,
        pubkey,
        visionclaw_domain::utils::visibility_filter::filter_enabled(),
    )
}

/// Positions in `graph.nodes` (the GPU's index space) the caller may see. Results the GPU
/// analysers return per position are filtered with this, never with [`VisibleIds`]: the two
/// agree only while the graph is compact, and mixing them is a compile error by design.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VisibleSlots(HashSet<u32>);

impl VisibleSlots {
    /// Whether position `slot` holds a visible node under its own id.
    pub fn contains(&self, slot: u32) -> bool {
        self.0.contains(&slot)
    }
    /// The positions as a set.
    pub fn as_set(&self) -> &HashSet<u32> {
        &self.0
    }
}

/// What one caller may see of one graph snapshot, for a caller whose view hides something.
/// The one ADR-060 "is anything hidden from this caller" decision: [`gate_for_graph`] (and its
/// async wrapper [`caller_gate`]) is the only constructor, and every gated analytics route,
/// whatever its key, takes its id or position set from here.
#[derive(Debug, Clone)]
pub struct CallerGate {
    graph: Arc<GraphData>,
    pubkey: Option<String>,
    view: OnceLock<Arc<GraphData>>,
    ids: VisibleIds,
    slots: VisibleSlots,
}

impl CallerGate {
    /// The whole graph the decision was taken over.
    pub fn graph(&self) -> &Arc<GraphData> {
        &self.graph
    }
    /// The caller's view of it ([`caller_view`]), built when it is first asked for: that cleans
    /// the text of every page. Who needs ids or numbers only takes them from the gate itself.
    pub fn view(&self) -> &Arc<GraphData> {
        self.view.get_or_init(|| {
            visionclaw_domain::utils::visibility_filter::visible_subgraph(
                &self.graph,
                self.pubkey.as_deref(),
                true,
            )
        })
    }
    /// Visible node ids.
    pub fn ids(&self) -> &VisibleIds {
        &self.ids
    }
    /// Visible GPU positions. A position counts only when its node is visible AND its id equals
    /// its position, so any drift fails closed rather than letting a hidden node through under
    /// a visible node's number.
    pub fn slots(&self) -> &VisibleSlots {
        &self.slots
    }
    /// The node id at GPU position `slot`, when that position is visible (fail closed).
    pub fn id_at_slot(&self, slot: usize) -> Option<u32> {
        u32::try_from(slot)
            .ok()
            .filter(|s| self.slots.contains(*s))
            .and_then(|s| self.graph.nodes.get(s as usize).map(|n| n.id))
    }
}

/// The caller's gate over `graph`, under the `PUBKEY_VISIBILITY_FILTER` flag. `None` means
/// no node is hidden from this caller (filter off, or every node visible): figures about the whole
/// graph pass through untouched. It asks the nodes, not whether [`caller_view_for`] gave back the same
/// graph: that is another one as soon as a page that is not in the graph has a link cut out of some
/// text, or a metadata row is left over from a deleted page. So `None` says nothing about text: a
/// route that gives out text takes it from the view.
pub fn gate_for_graph(graph: &Arc<GraphData>, pubkey: Option<&str>) -> Option<CallerGate> {
    gate_for_graph_with(
        graph,
        pubkey,
        visionclaw_domain::utils::visibility_filter::filter_enabled(),
    )
}

/// [`gate_for_graph`] with the visibility flag passed in, for tests.
pub fn gate_for_graph_with(
    graph: &Arc<GraphData>,
    pubkey: Option<&str>,
    filter_on: bool,
) -> Option<CallerGate> {
    if !visionclaw_domain::utils::visibility_filter::hides_nodes(graph, pubkey, filter_on) {
        return None;
    }
    let ids = VisibleIds::of(graph, pubkey, filter_on);
    let slots = graph
        .nodes
        .iter()
        .enumerate()
        .filter(|(i, n)| n.id as usize == *i && ids.contains(n.id))
        .map(|(i, _)| i as u32)
        .collect();
    Some(CallerGate {
        graph: Arc::clone(graph),
        pubkey: pubkey.map(str::to_owned),
        view: OnceLock::new(),
        ids,
        slots: VisibleSlots(slots),
    })
}

/// Whether no page of the present graph is hidden from this caller, so that a figure about the
/// whole graph or store tells them nothing ([`partial_size`]).
pub async fn sees_every_page(
    supervisor: &Addr<GraphServiceSupervisor>,
    pubkey: Option<&str>,
) -> Result<bool, String> {
    let graph = current_graph(supervisor).await?;
    let filter_on = visionclaw_domain::utils::visibility_filter::filter_enabled();
    Ok(partial_size(&graph, pubkey, filter_on).is_none())
}

/// [`gate_for_graph`] over the current graph. `Ok(None)` means nothing is hidden from this
/// caller, and the graph is not fetched at all when the filter is off. `Err` means the graph
/// could not be read; the route must then answer with an error rather than an unfiltered
/// result (fail closed).
pub async fn caller_gate(
    supervisor: &Addr<GraphServiceSupervisor>,
    pubkey: Option<&str>,
) -> Result<Option<CallerGate>, String> {
    if !visionclaw_domain::utils::visibility_filter::filter_enabled() {
        return Ok(None);
    }
    let graph = current_graph(supervisor).await?;
    Ok(gate_for_graph(&graph, pubkey))
}

/// The answer to a caller of a route with two ways: a GPU run over the whole graph (`whole`), or
/// `view` over their part of it when something is hidden from them.
///
/// A page can be hidden, or a hidden one added, while the run is under way. So `gate` is asked
/// again after it, and the whole result goes only to a caller who sees everything then too. `graph`
/// gives the present graph. `Err` when it cannot be read, or has other numbers after the run.
pub async fn whole_or_view<T, G>(
    graph: impl Fn() -> G,
    gate: impl Fn(&Arc<GraphData>) -> Option<CallerGate>,
    view: impl FnOnce(&CallerGate) -> T,
    whole: impl Future<Output = T>,
) -> Result<T, String>
where
    G: Future<Output = Result<Arc<GraphData>, String>>,
{
    let before = graph().await?;
    if let Some(gate) = gate(&before) {
        return Ok(view(&gate));
    }
    let (whole, gate) = after_run(before.numbering, graph, gate, whole).await?;
    Ok(match gate {
        Some(gate) => view(&gate),
        None => whole,
    })
}

/// The result of `run`, with what the caller may see of it by the graph after it. `numbering` is
/// [`GraphData::numbering`] from before the run.
pub async fn after_run<T, G>(
    numbering: u64,
    graph: impl Fn() -> G,
    gate: impl Fn(&Arc<GraphData>) -> Option<CallerGate>,
    run: impl Future<Output = T>,
) -> Result<(T, Option<CallerGate>), String>
where
    G: Future<Output = Result<Arc<GraphData>, String>>,
{
    let result = run.await;
    let graph = same_numbers(graph().await?, numbering)?;
    let gate = gate(&graph);
    Ok((result, gate))
}

/// The present graph, for results that name nodes by the numbers of a graph of this `numbering`
/// ([`GraphData::numbering`], read before the run). Ask after the run and decide by the answer
/// what the caller may see: an earlier view would pass a hidden page that has got the number of a
/// visible one since.
pub async fn graph_numbered(
    supervisor: &Addr<GraphServiceSupervisor>,
    numbering: u64,
) -> Result<Arc<GraphData>, String> {
    same_numbers(current_graph(supervisor).await?, numbering)
}

fn same_numbers(graph: Arc<GraphData>, numbering: u64) -> Result<Arc<GraphData>, String> {
    if graph.numbering != numbering {
        return Err("The graph changed during the run; try again in a moment".to_string());
    }
    Ok(graph)
}

/// The ontology class IRIs this caller may not see: the `owl_class_iri` of every node in the
/// whole graph that is not in the caller's view. The Oxigraph store still holds a formal class
/// whose page is private, so every ontology read surface drops these IRIs (and every edge and
/// axiom that names one) to make a hidden class read exactly as a class that was never stored.
pub fn hidden_class_iris(gate: &CallerGate) -> HashSet<String> {
    gate.graph
        .nodes
        .iter()
        .filter(|n| !gate.ids.contains(n.id))
        .filter_map(|n| n.owl_class_iri.clone())
        .collect()
}

/// The current graph, to judge the ontology store by. `Err` when it cannot be read, and for a graph
/// without a page: it looks the same as one that is not loaded yet, and would hide no class of the
/// store from anybody.
async fn graph_with_pages(
    supervisor: &Addr<GraphServiceSupervisor>,
) -> Result<Arc<GraphData>, String> {
    let graph = current_graph(supervisor).await?;
    if graph.nodes.is_empty() {
        return Err("no page is loaded".into());
    }
    Ok(graph)
}

/// [`graph_with_pages`] for a route, which answers [`pages_not_loaded`] without them.
pub async fn loaded_pages(
    supervisor: &Addr<GraphServiceSupervisor>,
) -> Result<Arc<GraphData>, actix_web::Error> {
    graph_with_pages(supervisor).await.map_err(pages_not_loaded)
}

/// The 503 of an ontology route while [`graph_with_pages`] has none. `why` goes to the log only.
pub fn pages_not_loaded(why: String) -> actix_web::Error {
    log::warn!("An ontology read was refused: {why}");
    let answer = actix_web::HttpResponse::ServiceUnavailable()
        .insert_header(("Retry-After", "5"))
        .json(serde_json::json!({
            "error": "graph_loading",
            "message": "The pages are not loaded yet; retry shortly."
        }));
    actix_web::error::InternalError::from_response(why, answer).into()
}

/// What is hidden from the caller of an ontology route: the [`HiddenClasses`] its reads pass
/// through. Empty when nothing is (filter off, or full access). Without a graph to judge by
/// ([`graph_with_pages`]), or with an unreadable `ontology`, it answers [`pages_not_loaded`] rather
/// than the unfiltered store.
///
/// [`HiddenClasses`]: crate::services::ontology_visibility::HiddenClasses
pub async fn caller_hidden_classes(
    supervisor: &Addr<GraphServiceSupervisor>,
    ontology: &dyn visionclaw_domain::ports::ontology_repository::OntologyRepository,
    caller: &crate::settings::OptionalAuth,
) -> Result<crate::services::ontology_visibility::HiddenClasses, actix_web::Error> {
    if !visionclaw_domain::utils::visibility_filter::filter_enabled() {
        return Ok(Default::default());
    }
    let graph = graph_with_pages(supervisor)
        .await
        .map_err(pages_not_loaded)?;
    let pubkey = caller_pubkey(caller);
    let hidden = hidden_classes(&graph, pubkey).with_unknown(&graph, pubkey, ontology);
    let hidden = hidden.await.map_err(pages_not_loaded)?;
    let hidden = hidden.with_only_named(ontology).await;
    hidden.map_err(pages_not_loaded)
}

/// The classes of [`hidden_class_iris`], and the links that text loses for the same caller. A page
/// can be hidden without being in the graph, so there can be links to cut where no class is hidden.
pub fn hidden_classes(
    graph: &Arc<GraphData>,
    pubkey: Option<&str>,
) -> crate::services::ontology_visibility::HiddenClasses {
    use visionclaw_domain::utils::visibility_filter::HiddenLinks;
    let iris = gate_for_graph_with(graph, pubkey, true)
        .map(|gate| hidden_class_iris(&gate))
        .unwrap_or_default();
    crate::services::ontology_visibility::HiddenClasses::from(iris)
        .with_links(HiddenLinks::for_caller(graph, pubkey, true))
}

/// What a caller may see of a validation report: the classes hidden from them, and whether they see
/// every page. `Err` as from [`graph_with_pages`], and for an unreadable `ontology`.
pub async fn report_reader(
    supervisor: &Addr<GraphServiceSupervisor>,
    ontology: &dyn visionclaw_domain::ports::ontology_repository::OntologyRepository,
    pubkey: Option<&str>,
) -> Result<(crate::services::ontology_visibility::HiddenClasses, bool), String> {
    if !visionclaw_domain::utils::visibility_filter::filter_enabled() {
        return Ok((Default::default(), true));
    }
    let graph = graph_with_pages(supervisor).await?;
    let hidden = hidden_classes(&graph, pubkey);
    let hidden = hidden.with_unknown(&graph, pubkey, ontology).await?;
    // The report has totals, so what is hidden has to be known before.
    let hidden = hidden.with_only_named(ontology).await?;
    let hidden = hidden.settled(ontology).await?;
    let sees_all = partial_size(&graph, pubkey, true).is_none() && hidden.is_empty();
    Ok((hidden, sees_all))
}

/// Node, edge and metadata-row counts of what a caller may see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct VisibleCounts {
    /// Visible nodes.
    pub nodes: usize,
    /// Edges with both endpoints visible.
    pub edges: usize,
    /// Metadata rows of visible nodes.
    pub metadata: usize,
}

/// The counts a reply may state for a caller: those of their view, so a hidden node, its edges
/// and its metadata row count exactly as if they did not exist (ADR-060). Used by
/// `/api/files/refresh_graph` and the `/wss` `state_sync`.
pub fn visible_counts(
    graph: &Arc<GraphData>,
    pubkey: Option<&str>,
    filter_on: bool,
) -> VisibleCounts {
    use visionclaw_domain::utils::visibility_filter::node_is_visible;
    let size = view_size(graph, pubkey, filter_on);
    let metadata = if filter_on {
        let seen = graph.nodes.iter().filter(|n| node_is_visible(n, pubkey));
        let rows: HashSet<&str> = seen.map(|n| n.metadata_id.as_str()).collect();
        let named = |row: &&String| rows.contains(row.as_str());
        graph.metadata.keys().filter(named).count()
    } else {
        graph.metadata.len()
    };
    VisibleCounts {
        nodes: size.nodes,
        edges: size.edges,
        metadata,
    }
}

/// The size of what a caller sees, if that is not everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewSize {
    /// Visible nodes.
    pub nodes: usize,
    /// Edges with both ends visible.
    pub edges: usize,
}

/// The size of the caller's view, `None` when no node is hidden from them. It counts what
/// [`caller_view_for`] would keep without building it, for what is asked often.
///
/// The supervisor answers with an empty graph when it cannot reach the graph actor, so an empty
/// graph never counts as everything.
pub fn partial_size(graph: &GraphData, pubkey: Option<&str>, filter_on: bool) -> Option<ViewSize> {
    use visionclaw_domain::utils::visibility_filter::node_is_visible;
    if graph.nodes.is_empty() {
        return Some(ViewSize { nodes: 0, edges: 0 });
    }
    let shown: Vec<bool> = graph
        .nodes
        .iter()
        .map(|n| !filter_on || node_is_visible(n, pubkey))
        .collect();
    let nodes = shown.iter().filter(|shown| **shown).count();
    if nodes == shown.len() {
        return None;
    }
    // The graph actor gives each node the number of its position, which spares hashing both ends of
    // every edge.
    let mut numbered = graph.nodes.iter().map(|n| n.id as usize).enumerate();
    let edges = if numbered.all(|(position, id)| position == id) {
        let seen = |id: u32| shown.get(id as usize).copied().unwrap_or(false);
        let both = |e: &&Edge| seen(e.source) && seen(e.target);
        graph.edges.iter().filter(both).count()
    } else {
        let visible = graph.nodes.iter().zip(&shown).filter(|(_, shown)| **shown);
        let ids: HashSet<u32> = visible.map(|(n, _)| n.id).collect();
        let both = |e: &&Edge| ids.contains(&e.source) && ids.contains(&e.target);
        graph.edges.iter().filter(both).count()
    };
    Some(ViewSize { nodes, edges })
}

/// The size of the caller's view, without building it: [`partial_size`], or the whole graph's.
pub fn view_size(graph: &GraphData, pubkey: Option<&str>, filter_on: bool) -> ViewSize {
    partial_size(graph, pubkey, filter_on).unwrap_or(ViewSize {
        nodes: graph.nodes.len(),
        edges: graph.edges.len(),
    })
}

/// Fetch the current graph, or a message saying why it is unavailable.
pub async fn current_graph(
    supervisor: &Addr<GraphServiceSupervisor>,
) -> Result<Arc<GraphData>, String> {
    match supervisor.send(GetGraphData).await {
        Ok(reply) => reply,
        Err(e) => Err(format!("graph service unavailable: {e}")),
    }
}

#[cfg(test)]
mod gate_keying_tests {
    use super::*;
    use visionclaw_domain::models::node::Node;

    /// Nodes 0 and 1, both public or with node 1 hidden.
    fn two(numbering: u64, hidden: bool) -> Arc<GraphData> {
        let node = |id: u32, public: bool| {
            let mut n = Node::new_with_id(format!("n{id}"), None);
            n.id = id;
            n.metadata.insert("public".into(), public.to_string());
            n
        };
        Arc::new(GraphData {
            nodes: vec![node(0, true), node(1, !hidden)],
            numbering,
            ..GraphData::default()
        })
    }

    #[actix_rt::test]
    async fn the_whole_result_goes_only_to_those_who_see_everything_after_the_run_too() {
        let answer = async |before: Arc<GraphData>, after: Arc<GraphData>| {
            let now = std::cell::RefCell::new(before);
            let ran = std::cell::Cell::new(false);
            let run = async {
                ran.set(true);
                now.replace(after);
                "whole".to_string()
            };
            let answer = whole_or_view(
                || std::future::ready(Ok(now.borrow().clone())),
                |graph| gate_for_graph_with(graph, None, true),
                |gate| format!("{} of 2", gate.view().nodes.len()),
                run,
            )
            .await;
            (answer, ran.get())
        };
        let (open, hidden) = (|| two(1, false), || two(1, true));
        assert_eq!(answer(open(), open()).await, (Ok("whole".into()), true));
        assert_eq!(answer(open(), hidden()).await, (Ok("1 of 2".into()), true));
        assert_eq!(answer(hidden(), open()).await, (Ok("1 of 2".into()), false));
        let (refused, _) = answer(open(), two(2, false)).await;
        assert!(refused.unwrap_err().contains("changed during the run"));
    }

    /// A non-compact graph, as after a `remove_node`: ids 0, 2, 3 at positions 0, 1, 2.
    /// Node 3 is private to nobody we know, so it is hidden from an anonymous caller.
    fn non_compact() -> Arc<GraphData> {
        let node = |id: u32, public: bool| {
            let mut n = Node::new_with_id(format!("n{id}"), None);
            n.id = id;
            n.metadata.insert("public".into(), public.to_string());
            n
        };
        Arc::new(GraphData {
            nodes: vec![node(0, true), node(2, true), node(3, false)],
            ..GraphData::default()
        })
    }

    #[test]
    fn ids_and_positions_are_distinct_sets_on_a_non_compact_graph() {
        let gate = gate_for_graph_with(&non_compact(), None, true).expect("node 3 is hidden");
        // By id: both visible nodes, wherever they sit.
        assert!(gate.ids().contains(0));
        assert!(gate.ids().contains(2));
        assert!(
            !gate.ids().contains(3),
            "the hidden node is never visible by id"
        );
        // By position: only position 0, whose id equals its position. Position 1 holds id 2,
        // so a GPU answer at position 1 cannot be trusted to name node 2 (fail closed), and
        // position 2 holds the hidden node 3.
        assert!(gate.slots().contains(0));
        assert!(!gate.slots().contains(1), "id/position drift fails closed");
        assert!(
            !gate.slots().contains(2),
            "the hidden node's position is never visible"
        );
        assert_eq!(gate.id_at_slot(0), Some(0));
        assert_eq!(gate.id_at_slot(1), None);
        assert_eq!(gate.id_at_slot(2), None);
        assert_eq!(gate.id_at_slot(usize::MAX), None);
    }

    #[test]
    fn nothing_hidden_or_filter_off_means_no_gate() {
        let g = non_compact();
        assert!(gate_for_graph_with(&g, None, false).is_none());
        let all_public = Arc::new(GraphData {
            nodes: g
                .nodes
                .iter()
                .cloned()
                .map(|mut n| {
                    n.metadata.insert("public".into(), "true".into());
                    n
                })
                .collect(),
            ..GraphData::default()
        });
        assert!(gate_for_graph_with(&all_public, None, true).is_none());
    }
}

#[cfg(test)]
mod routing_tests {
    use super::*;
    use visionclaw_domain::models::metadata::Metadata;
    use visionclaw_domain::models::node::Node;

    /// Every node public, plus one metadata row no node names (a deleted page's leftover).
    fn all_public_with_orphan_metadata() -> Arc<GraphData> {
        let mut g = GraphData::default();
        for id in 0..3u32 {
            let mut n = Node::new_with_id(format!("p{id}.md"), None);
            n.id = id;
            n.metadata.insert("public".into(), "true".into());
            g.metadata.insert(format!("p{id}.md"), Metadata::default());
            g.nodes.push(n);
        }
        g.metadata.insert("orphan.md".into(), Metadata::default());
        Arc::new(g)
    }

    #[test]
    fn orphan_metadata_alone_does_not_gate_a_caller_who_sees_every_node() {
        // No node is hidden, so the whole-graph GPU route (the only writer of
        // node_analytics) must be taken, not the CPU visible-subgraph route.
        let g = all_public_with_orphan_metadata();
        assert!(
            gate_for_graph_with(&g, Some("anyone"), true).is_none(),
            "a caller who sees every node must not be routed to the CPU view path"
        );
    }

    #[test]
    fn a_genuinely_hidden_node_still_gates() {
        let mut g = (*all_public_with_orphan_metadata()).clone();
        g.nodes[2].metadata.insert("public".into(), "false".into());
        assert!(gate_for_graph_with(&Arc::new(g), Some("anyone"), true).is_some());
    }
}

#[cfg(test)]
mod visible_counts_tests {
    use super::*;
    use visionclaw_domain::models::edge::Edge;
    use visionclaw_domain::models::metadata::Metadata;
    use visionclaw_domain::models::node::Node;

    /// Public 0 and 1 joined by an edge; when `with_hidden`, a hidden 2 with an edge to 0 and a
    /// metadata row of its own.
    fn graph(with_hidden: bool) -> Arc<GraphData> {
        let mut g = GraphData::default();
        let n = with_hidden.then_some(3).unwrap_or(2);
        for id in 0..n {
            let mut node = Node::new_with_id(format!("p{id}.md"), None);
            node.id = id;
            if id < 2 {
                node.metadata.insert("public".into(), "true".into());
            }
            g.metadata.insert(format!("p{id}.md"), Metadata::default());
            g.nodes.push(node);
        }
        g.edges.push(Edge::new(0, 1, 1.0));
        if with_hidden {
            g.edges.push(Edge::new(0, 2, 1.0));
        }
        Arc::new(g)
    }

    #[test]
    fn a_hidden_node_counts_exactly_as_one_that_does_not_exist() {
        assert_eq!(
            visible_counts(&graph(true), None, true),
            visible_counts(&graph(false), None, true)
        );
        assert_eq!(
            visible_counts(&graph(true), None, false),
            VisibleCounts {
                nodes: 3,
                edges: 2,
                metadata: 3
            },
            "the filter off counts everything"
        );
    }
}

#[cfg(test)]
mod hidden_class_tests {
    use super::*;
    use visionclaw_domain::models::node::Node;

    fn graph() -> Arc<GraphData> {
        let node = |id: u32, public: bool, iri: Option<&str>| {
            let mut n = Node::new_with_id(format!("n{id}"), None);
            n.id = id;
            n.owl_class_iri = iri.map(str::to_string);
            n.metadata.insert("public".into(), public.to_string());
            n
        };
        Arc::new(GraphData {
            nodes: vec![
                node(0, true, Some("urn:c:Visible")),
                node(1, false, Some("urn:c:Hidden")),
                node(2, false, None),
            ],
            ..GraphData::default()
        })
    }

    #[test]
    fn the_deny_list_is_the_class_iris_of_nodes_outside_the_view() {
        let gate = gate_for_graph_with(&graph(), None, true).expect("two nodes are hidden");
        let hidden = hidden_class_iris(&gate);
        assert_eq!(
            hidden,
            HashSet::from(["urn:c:Hidden".to_string()]),
            "only hidden nodes' class IRIs; a hidden node without one adds nothing"
        );
    }

    #[test]
    fn full_access_has_no_gate_so_no_deny_list() {
        assert!(gate_for_graph_with(&graph(), None, false).is_none());
    }
}
