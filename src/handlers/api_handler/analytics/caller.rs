//! Who asks an analytics route, and how the route reads the graph to judge them.
//!
//! Each route that can answer with a whole-graph GPU run has a function that takes a [`Caller`]
//! and the GPU routes instead of the whole `AppState`, so that a test can change the graph while
//! the run is under way.

use std::cell::RefCell;
use std::future::Future;
use std::sync::{Arc, Weak};

use futures_util::future::LocalBoxFuture;

use crate::handlers::graph_access::{
    current_graph, partial_size, whole_or_view, CallerGate, ViewSize,
};
use crate::AppState;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::utils::visibility_filter::filter_enabled;

/// The caller's gate over a graph, by their pubkey: `gate_for_graph` or `node_gate_for_graph`.
type GateFor = fn(&Arc<GraphData>, Option<&str>) -> Option<CallerGate>;

/// The present graph, or why it cannot be read.
type GraphReader = dyn Fn() -> LocalBoxFuture<'static, Result<Arc<GraphData>, String>>;

/// One caller of one route, or of one socket for as long as it is open.
pub(crate) struct Caller {
    graph: Box<GraphReader>,
    pubkey: Option<String>,
    gate: GateFor,
    filter_on: bool,
    /// The last answer of [`Self::partial_size`] and the graph it is about. A graph that changes
    /// becomes another allocation while this points to it (`Arc::make_mut`), and its address is
    /// not used again, so the same pointer is the same graph.
    size: RefCell<(Weak<GraphData>, Option<ViewSize>)>,
}

impl Caller {
    /// The caller with `pubkey` (`None` is anonymous) on a running server.
    pub fn of(app_state: &AppState, pubkey: Option<&str>, gate: GateFor) -> Self {
        let supervisor = app_state.graph_service_addr.clone();
        Self {
            graph: Box::new(move || {
                let supervisor = supervisor.clone();
                Box::pin(async move { current_graph(&supervisor).await })
            }),
            pubkey: pubkey.map(str::to_owned),
            gate,
            filter_on: filter_enabled(),
            size: RefCell::default(),
        }
    }

    /// The present graph.
    pub async fn graph(&self) -> Result<Arc<GraphData>, String> {
        (self.graph)().await
    }

    /// The size of what this caller sees now, if that is not everything
    /// ([`graph_access::partial_size`](partial_size)). Counted once for each state of the graph.
    pub async fn partial_size(&self) -> Result<Option<ViewSize>, String> {
        let graph = self.graph().await?;
        let mut last = self.size.borrow_mut();
        if !std::ptr::eq(last.0.as_ptr(), Arc::as_ptr(&graph)) {
            let size = partial_size(&graph, self.pubkey.as_deref(), self.filter_on);
            *last = (Arc::downgrade(&graph), size);
        }
        Ok(last.1)
    }

    /// Whether nothing is hidden from this caller now.
    pub async fn sees_everything(&self) -> Result<bool, String> {
        Ok(self.partial_size().await?.is_none())
    }

    /// [`whole_or_view`] for this caller.
    pub async fn whole_or_view<T>(
        &self,
        view: impl FnOnce(&CallerGate) -> T,
        whole: impl Future<Output = T>,
    ) -> Result<T, String> {
        let gate = |graph: &Arc<GraphData>| (self.gate)(graph, self.pubkey.as_deref());
        whole_or_view(&self.graph, gate, view, whole).await
    }
}

#[cfg(all(test, feature = "gpu"))]
mod tests {
    //! Every route, with a page hidden or the numbers changed while its run is under way.
    use std::cell::Cell;
    use std::rc::Rc;

    use actix::Actor;
    use actix_web::HttpResponse;
    use serde_json::json;
    use visionclaw_domain::models::edge::Edge;
    use visionclaw_domain::models::node::Node;

    use super::*;
    use crate::actors::gpu::analytics_telemetry::ExecutionPath;
    use crate::actors::gpu::connected_components_actor::{
        ConnectedComponentsResult, ConnectedComponentsStats,
    };
    use crate::actors::gpu::shortest_path_actor::{APSPResult, SSSPResult};
    use crate::handlers::api_handler::analytics::gpu_routes::{
        gpu_result_fixture, pagerank_fixture,
        stub::{routes, StubGpu},
        GpuAnalyticsRoutes,
    };
    use crate::handlers::api_handler::analytics::{
        answer_communities, pagerank_handlers as pagerank, pathfinding as path,
        performance_handlers as perf,
    };
    use crate::handlers::graph_access::node_gate_for_graph_with;

    /// Stands in every whole-graph result of the stub and in no answer over a view.
    const WHOLE: u32 = 987_654;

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

    /// A GPU whose every answer carries [`WHOLE`] and which calls `during_run` at each request.
    fn gpu(during_run: impl FnMut() + 'static) -> StubGpu {
        let mut community = gpu_result_fixture();
        community.iterations = WHOLE;
        let mut pagerank = pagerank_fixture();
        pagerank.iterations = WHOLE;
        StubGpu {
            community: Some(community),
            pagerank: Some(pagerank),
            sssp: Some(SSSPResult {
                distances: vec![0.0, 1.0],
                source_idx: 0,
                nodes_reached: WHOLE as usize,
                max_distance: 1.0,
                computation_time_ms: 1,
            }),
            apsp: Some(APSPResult {
                distances: vec![0.0; 4],
                num_nodes: 2,
                num_landmarks: 1,
                landmarks: vec![0],
                avg_error_estimate: 0.0,
                computation_time_ms: u64::from(WHOLE),
            }),
            components: Some(ConnectedComponentsResult {
                labels: vec![0, 0],
                num_components: 1,
                component_sizes: vec![2],
                largest_component_size: 2,
                is_connected: true,
                iterations: WHOLE,
                computation_time_ms: 1,
                execution_path: ExecutionPath::Gpu,
            }),
            during_run: Some(Box::new(during_run)),
            ..Default::default()
        }
    }

    /// `route` asked by an anonymous caller while the graph goes from `before` to `after` during
    /// the run: the body of its answer, and whether the GPU ran.
    async fn asked(
        route: &impl AsyncFn(&Caller, Option<&GpuAnalyticsRoutes>) -> actix_web::Result<HttpResponse>,
        before: Arc<GraphData>,
        after: Arc<GraphData>,
    ) -> (String, bool) {
        let now = Rc::new(RefCell::new(before));
        let ran = Rc::new(Cell::new(false));
        let stub = {
            let (now, ran) = (now.clone(), ran.clone());
            gpu(move || {
                ran.set(true);
                now.replace(after.clone());
            })
            .start()
        };
        let caller = Caller {
            graph: Box::new(move || Box::pin(std::future::ready(Ok(now.borrow().clone())))),
            pubkey: None,
            gate: |graph, pubkey| node_gate_for_graph_with(graph, pubkey, true),
            filter_on: true,
            size: RefCell::default(),
        };
        let response = route(&caller, Some(&routes(&stub))).await.expect("a reply");
        let body = actix_web::body::to_bytes(response.into_body())
            .await
            .expect("a body");
        (String::from_utf8(body.to_vec()).unwrap(), ran.get())
    }

    async fn is_judged_after_the_run(
        route: impl AsyncFn(&Caller, Option<&GpuAnalyticsRoutes>) -> actix_web::Result<HttpResponse>,
    ) {
        let whole = |body: &str| body.contains(&WHOLE.to_string());
        let good = |body: &str| body.contains("\"success\":true");
        let (open, hidden) = (|| two(1, false), || two(1, true));

        let (body, ran) = asked(&route, open(), open()).await;
        assert!(ran && good(&body) && whole(&body), "nothing hidden: {body}");
        let (body, ran) = asked(&route, open(), hidden()).await;
        assert!(
            ran && good(&body) && !whole(&body),
            "hidden during the run: {body}"
        );
        let (body, ran) = asked(&route, hidden(), open()).await;
        assert!(
            !ran && good(&body) && !whole(&body),
            "hidden before: {body}"
        );
        let (body, ran) = asked(&route, open(), two(2, false)).await;
        assert!(
            ran && !whole(&body) && body.contains("changed during the run"),
            "other numbers: {body}"
        );
    }

    fn request<T: serde::de::DeserializeOwned>(body: serde_json::Value) -> T {
        serde_json::from_value(body).expect("a request")
    }

    #[actix_rt::test]
    async fn communities_are_judged_after_the_run() {
        let r = request(json!({ "algorithm": "louvain" }));
        is_judged_after_the_run(async |c, gpu| answer_communities(c, gpu, &r).await).await;
    }

    #[actix_rt::test]
    async fn pagerank_is_judged_after_the_run() {
        let r = request(json!({}));
        is_judged_after_the_run(async |c, gpu| pagerank::answer_compute(c, gpu, &r).await).await;
    }

    #[actix_rt::test]
    async fn the_cached_pagerank_is_judged_after_it_is_read() {
        is_judged_after_the_run(async |c, gpu| pagerank::answer_cached(c, gpu).await).await;
    }

    #[actix_rt::test]
    async fn sssp_is_judged_after_the_run() {
        let r = request(json!({ "sourceIdx": 0 }));
        is_judged_after_the_run(async |c, gpu| path::answer_sssp(c, gpu, &r).await).await;
    }

    #[actix_rt::test]
    async fn apsp_is_judged_after_the_run() {
        let r = request(json!({}));
        is_judged_after_the_run(async |c, gpu| path::answer_apsp(c, gpu, &r).await).await;
    }

    #[actix_rt::test]
    async fn components_are_judged_after_the_run() {
        let r = request(json!({}));
        is_judged_after_the_run(async |c, gpu| path::answer_components(c, gpu, &r).await).await;
    }

    #[actix_rt::test]
    async fn a_path_by_sssp_is_judged_after_the_run() {
        let r = request(json!({ "sourceId": 0, "targetId": 0, "algorithm": "sssp" }));
        is_judged_after_the_run(async |c, gpu| path::answer_path_by_sssp(c, gpu, &r).await).await;
    }

    /// The start is looked up in one reading of the graph and the run judged by a later one. New
    /// numbers in between would let the run start at another page.
    #[actix_rt::test]
    async fn a_path_is_refused_if_the_numbers_changed_before_the_run() {
        let r = request(json!({ "sourceId": 0, "targetId": 0, "algorithm": "sssp" }));
        let readings = Cell::new(0);
        let caller = Caller {
            graph: Box::new(move || {
                readings.set(readings.get() + 1);
                let numbering = if readings.get() == 1 { 1 } else { 2 };
                Box::pin(std::future::ready(Ok(two(numbering, false))))
            }),
            pubkey: None,
            gate: |graph, pubkey| node_gate_for_graph_with(graph, pubkey, true),
            filter_on: true,
            size: RefCell::default(),
        };
        let stub = gpu(|| ()).start();
        let response = path::answer_path_by_sssp(&caller, Some(&routes(&stub)), &r).await;
        assert_eq!(response.expect("a reply").status(), 503);
    }

    /// An anonymous caller of a server with this graph.
    fn anyone_on(graph: Arc<GraphData>) -> Caller {
        Caller {
            graph: Box::new(move || Box::pin(std::future::ready(Ok(graph.clone())))),
            pubkey: None,
            gate: |graph, pubkey| node_gate_for_graph_with(graph, pubkey, true),
            filter_on: true,
            size: RefCell::default(),
        }
    }

    /// The engine lays out the whole graph. Its size minus what one sees is the number of hidden
    /// pages.
    #[actix_rt::test]
    async fn the_size_of_the_layout_is_that_of_what_the_caller_sees() {
        let edges = |graph: Arc<GraphData>| {
            let mut graph = Arc::unwrap_or_clone(graph);
            graph.nodes.push(graph.nodes[0].clone());
            graph.nodes[2].id = 2;
            graph.edges = vec![Edge::new(0, 1, 1.0), Edge::new(0, 2, 1.0)];
            Arc::new(graph)
        };
        for (graph, nodes, entries) in [
            (edges(two(1, false)), 3, 4),
            (edges(two(1, true)), 2, 2),
            (Arc::default(), 0, 0),
        ] {
            let engine = perf::physics_stats_fixture(3, 4);
            let told = perf::stats_for(&anyone_on(graph), engine).await.unwrap();
            assert_eq!(
                (told.nodes_count, told.edges_count, told.num_edges),
                (nodes, entries, entries)
            );
            assert_eq!(told.iteration_count, 412, "not a size: as the engine says");
        }
    }

    /// A socket asks at every tick: the size is counted again exactly when the graph changed, also
    /// if it changed in place, as the graph actor does it.
    #[actix_rt::test]
    async fn the_size_is_counted_once_for_each_state_of_the_graph() {
        let now = Rc::new(RefCell::new(two(1, true)));
        let caller = Caller {
            graph: {
                let now = now.clone();
                Box::new(move || Box::pin(std::future::ready(Ok(now.borrow().clone()))))
            },
            ..anyone_on(Arc::default())
        };
        let size = |nodes| Some(ViewSize { nodes, edges: 0 });
        assert_eq!(caller.partial_size().await, Ok(size(1)));
        // An answer nobody would count shows that the same graph is not counted again.
        caller.size.borrow_mut().1 = size(77);
        assert_eq!(caller.partial_size().await, Ok(size(77)));

        Arc::make_mut(&mut *now.borrow_mut()).nodes[1]
            .metadata
            .insert("public".into(), "true".into());
        assert_eq!(caller.partial_size().await, Ok(None));
        Arc::make_mut(&mut *now.borrow_mut()).nodes[0]
            .metadata
            .insert("public".into(), "false".into());
        assert_eq!(caller.partial_size().await, Ok(size(1)));
    }

    /// Counting is a second reading of the rule; it must agree with the view that is served.
    #[actix_rt::test]
    async fn the_size_is_that_of_the_view() {
        let mut graph = GraphData::default();
        for id in 0..60u32 {
            let mut n = Node::new_with_id(format!("n{id}"), None);
            n.id = id;
            n.metadata
                .insert("public".into(), (id % 3 != 0).to_string());
            if id % 6 == 0 {
                n.metadata.insert("owner_pubkey".into(), "aa".repeat(32));
            }
            graph.nodes.push(n);
            graph.edges.push(Edge::new(id, (id * 7 + 1) % 60, 1.0));
        }
        // The same with other numbers than those of the positions.
        let mut elsewhere = graph.clone();
        elsewhere.nodes.reverse();
        let owner = "aa".repeat(32);
        for graph in [Arc::new(graph), Arc::new(elsewhere)] {
            for (who, on) in [(None, true), (Some(owner.as_str()), true), (None, false)] {
                let gate = node_gate_for_graph_with(&graph, who, on);
                let view = gate.map(|g| (g.view().nodes.len(), g.view().edges.len()));
                let size = partial_size(&graph, who, on).map(|s| (s.nodes, s.edges));
                assert_eq!(size, view, "{who:?}, {on}");
                assert_eq!(size.is_some(), on);
            }
        }
    }

    /// What a tick of the analytics socket costs a restricted caller:
    /// `cargo test --lib what_a_tick_costs -- --ignored --nocapture`.
    #[actix_rt::test]
    #[ignore = "measures"]
    async fn what_a_tick_costs() {
        let mut graph = GraphData::default();
        for id in 0..10_000u32 {
            let mut n = Node::new_with_id(format!("page {id}"), None);
            n.id = id;
            n.metadata
                .insert("public".into(), (id % 5 != 0).to_string());
            graph.nodes.push(n);
        }
        let ends = (0..180_000u32).map(|i| (i % 10_000, (i * 7919 + 13) % 10_000));
        graph.edges = ends.map(|(a, b)| Edge::new(a, b, 1.0)).collect();
        let caller = anyone_on(Arc::new(graph));
        let took = |runs: u32, start: std::time::Instant| start.elapsed() / runs;

        let graph = caller.graph().await.unwrap();
        let start = std::time::Instant::now();
        for _ in 0..20 {
            std::hint::black_box((caller.gate)(&graph, None));
        }
        println!("a view: {:?}", took(20, start));
        let start = std::time::Instant::now();
        for _ in 0..20 {
            std::hint::black_box(partial_size(&graph, None, true));
        }
        println!("its size: {:?}", took(20, start));
        caller.partial_size().await.unwrap();
        let start = std::time::Instant::now();
        for _ in 0..20_000 {
            std::hint::black_box(caller.partial_size().await).unwrap();
        }
        println!("the size, graph unchanged: {:?}", took(20_000, start));
    }

    #[actix_rt::test]
    async fn without_a_graph_no_size_is_told() {
        let caller = Caller {
            graph: Box::new(|| Box::pin(std::future::ready(Err("no graph".to_string())))),
            ..anyone_on(Arc::default())
        };
        let engine = perf::physics_stats_fixture(3, 4);
        assert!(perf::stats_for(&caller, engine).await.is_err());
    }

    #[actix_rt::test]
    async fn the_number_of_components_is_for_those_who_see_everything() {
        let stats = ConnectedComponentsStats {
            total_computations: 3,
            avg_computation_time_ms: 1.0,
            avg_num_components: 4.0,
            last_num_components: 5,
        };
        for (graph, hidden) in [
            (two(1, false), false),
            (two(1, true), true),
            // The graph actor could not be reached.
            (Arc::default(), true),
        ] {
            let caller = anyone_on(graph);
            let told = path::components_stats_for(&caller, &stats).await.unwrap();
            assert_eq!(told["total_computations"], 3);
            for key in ["avg_num_components", "last_num_components"] {
                assert_eq!(told.get(key).is_none(), hidden, "{key}");
            }
        }
    }
}
