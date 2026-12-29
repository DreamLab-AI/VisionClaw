// src/services/github_sync_service.rs
//! Corpus Sync Service (ADR-2114)
//!
//! Synchronises the markdown corpus into Oxigraph. The corpus is read through
//! the [`CorpusSource`] port — a mounted vault directory by default, the GitHub
//! repository when selected — and everything downstream of the listing is
//! source-agnostic: parse -> dual graph -> post-sync Whelk reasoning ->
//! inferred-edge materialisation -> `ReloadGraphFromDatabase`.
//!
//! The type keeps its historical `GitHubSyncService` name; renaming it across
//! its 50-odd call sites is deliberately left out of this change.
//! - Parses every page once through `page_parser::parse_page` (`vault_core`);
//!   frontmatter `public: true` pages become knowledge graph nodes
//! - Pages declaring `type: Class|Property|Individual` under `knowledge/`
//!   become ontology nodes, their vocabulary-declared relations typed edges,
//!   and the assert graph is rebuilt from them for Whelk
//! - Uses the source's change marker to process only changed pages (unless FORCE_FULL_SYNC=1)
//! - Batch processing (50 files) to avoid memory issues with large repositories

use crate::adapters::oxigraph_ontology_repository::{OxigraphOntologyRepository, GRAPH_ONTOLOGY};
use crate::adapters::whelk_inference_engine::WhelkInferenceEngine;
use crate::adapters::{SqliteCandidateRepository, SqliteSettingsRepository};
use crate::ports::knowledge_graph_repository::KnowledgeGraphRepository;
use crate::services::candidate_erasure;
use crate::services::corpus_source::{CorpusPage, CorpusSource};
use crate::services::decision_elevation::{decision_page_quads_logged, DECISIONS_DIR};
use crate::services::inferred_edge_materialiser as mat;
use crate::services::markdown_mirror::{MirrorPaths, SyncOutcome, SyncedPages};
use crate::services::page_claims::{self, Claim, SharedNode, Standing, FILE_TOKEN_KEY};
use crate::services::page_parser::{parse_page, ParsedPage, ONTOLOGY_VAULT_PREFIX};
use crate::services::parsers::KnowledgeGraphParser;
use crate::services::withheld_pages::{self, Reach, Withheld};
use futures::stream::{FuturesUnordered, StreamExt};
use log::{debug, error, info, warn};
use oxigraph::model::Quad;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::RwLock;
use vault_core::apply::{approval_state, ApprovalState};
use vault_core::vocabulary::Vocabulary;
use visionclaw_domain::models::canonical_entity::{CanonicalEntity, EntityKind};
use visionclaw_domain::models::edge::{Edge, DOMAIN_MEMBER_EDGE_TYPE};
use visionclaw_domain::ports::inference_engine::InferenceEngine;
use visionclaw_domain::ports::ontology_repository::{AxiomType, OntologyRepository, OwlAxiom};
use visionclaw_domain::relations::{PredicateClass, Producer, Quarantine, RelationSchema};
use visionclaw_domain::utils::visibility_filter::node_is_visible;
use visionclaw_domain::utils::withheld_names::WithheldPage;

/// Outcome of ADR-2071 inferred-edge selection on the post-sync Whelk path.
///
/// Split out from `run_post_sync_reasoning` so the selection rules are exercisable
/// without a repository, a reasoner or a live corpus — see the tests at the foot of
/// this file, which pin the new shared-module behaviour against a reference copy of
/// the superseded hand-rolled loop.
#[derive(Debug, Default)]
pub(crate) struct InferredEdgeSelection {
    /// Tagged edges to write, already asserted-pair suppressed and capped.
    pub edges: Vec<Edge>,
    /// `SubClassOf` axioms that survived the vacuous-axiom filter.
    pub considered_axioms: usize,
    /// `(child, parent)` IRI pairs left after the transitive reduction.
    pub immediate_pairs: usize,
    /// Endpoints of those pairs that no node could be resolved for (coverage gate).
    pub unresolved_endpoints: usize,
}

/// What [`write_inferred_links`] did.
struct InferredLinks {
    selection: InferredEdgeSelection,
    written: usize,
    removed: usize,
    errors: Vec<String>,
}

/// Bring the stored inferred links to what `graph` and the closure select.
///
/// The selected links are written, then the stored inferred links that are no
/// longer selected are removed, and nothing else: an asserted link stays, also
/// one stored under the same subject as an inferred one. Nothing is removed
/// after an incomplete listing, or when the reasoner gave no closure.
async fn write_inferred_links(
    repo: &dyn KnowledgeGraphRepository,
    graph: &visionclaw_domain::models::graph::GraphData,
    axioms: &[OwlAxiom],
    view_axioms: &[OwlAxiom],
    resolve: &(dyn Fn(&str) -> Option<u32> + Sync),
    is_public: &(dyn Fn(u32) -> bool + Sync),
    listing_complete: bool,
) -> InferredLinks {
    let mut selection = GitHubSyncService::select_inferred_edges_for_sync(
        axioms,
        view_axioms,
        resolve,
        &mat::asserted_pairs(&graph.edges),
        is_public,
    );
    let edges = std::mem::take(&mut selection.edges);
    let kept: std::collections::HashSet<(u32, u32)> =
        edges.iter().map(|e| (e.source, e.target)).collect();
    let mut done = InferredLinks {
        selection,
        written: 0,
        removed: 0,
        errors: Vec::new(),
    };
    if !edges.is_empty() {
        match repo.batch_add_edges(edges).await {
            Ok(ids) => done.written = ids.len(),
            Err(e) => {
                warn!("Failed to write inferred edges: {}", e);
                done.errors.push(format!("inferred_edge_write: {e}"));
                return done;
            }
        }
    }
    if !listing_complete || axioms.is_empty() {
        return done;
    }
    let asserted: std::collections::HashSet<&str> = graph
        .edges
        .iter()
        .filter(|e| !mat::edge_is_inferred(e))
        .map(|e| e.id.as_str())
        .collect();
    let stale: Vec<String> = graph
        .edges
        .iter()
        .filter(|e| mat::edge_is_inferred(e))
        .filter(|e| !kept.contains(&(e.source, e.target)) && !asserted.contains(e.id.as_str()))
        .map(|e| e.id.clone())
        .collect();
    let count = stale.len();
    if count > 0 {
        match repo.batch_remove_edges(stale).await {
            Ok(()) => done.removed = count,
            Err(e) => {
                warn!("Failed to remove outdated inferred edges: {}", e);
                done.errors.push(format!("inferred_edge_removal: {e}"));
            }
        }
    }
    done
}

/// The closure of the store as an anonymous reader of `graph` sees it.
async fn anonymous_closure(
    ontology: &dyn OntologyRepository,
    graph: &Arc<visionclaw_domain::models::graph::GraphData>,
) -> Result<Vec<OwlAxiom>, String> {
    let hidden = crate::handlers::graph_access::hidden_classes(graph, None)
        .with_unknown(graph, None, ontology)
        .await?
        .with_only_named(ontology)
        .await?;
    let view = crate::services::ontology_view_reasoner::ViewReasoner::new()
        .closure(ontology, &hidden)
        .await?;
    Ok(view.inferred_axioms.clone())
}

const BATCH_SIZE: usize = 50;

/// Sync-database key holding the identity
/// ([`crate::services::corpus_source::SourceDescriptor::identity`]) of the
/// source the current store was built from.
const SOURCE_IDENTITY_KEY: &str = "corpus_source_identity";

/// Sync-database key holding the publication rule the stored graph was judged
/// by: [`PUBLICATION_RULE`], the corpus vocabulary's version and its roster. When
/// one changes, a sync reads every page again, changed or not.
const PUBLICATION_RULE_KEY: &str = "corpus_publication_rule";

/// Sync-database key that is "1" from before a full sync empties the store until its outcome is
/// recorded. The page markers outlive the emptied store, so if the server stops in between, only
/// this tells the next sync that the pages are not stored. It is [`REFILL_UNFINISHED`] while a store
/// that lost its pages is filled again.
const FULL_SYNC_UNFINISHED_KEY: &str = "corpus_full_sync_unfinished";

/// The next sync reads every page too, but does not empty the store.
const REFILL_UNFINISHED: &str = "refill";

/// What comes before the roster's digest in the recorded rule.
const ROSTER_PART: &str = ";roster=";

/// Names the current publication rule. Change it with any change to which
/// pages are public or to what a node keeps of its page (since 2026-12-24 its
/// aliases and the token of its file), or stored nodes keep the old answer until their page is edited. `the_publication_rule_name_changes_with_the_rule` fails otherwise.
const PUBLICATION_RULE: &str = "2026-12-24.2";

// Predicate → relation routing, weights, the co-citation value and the
// fan-out bound all live in `crates/visionclaw-domain/data/relations.yaml` (ADR-2204 D1), read through
// `visionclaw_domain::relations`.

#[derive(Debug, Clone)]
pub struct SyncStatistics {
    pub total_files: usize,
    pub kg_files_processed: usize,
    /// File name of each published page this sync stored. A page that was held
    /// back, could not be read, or whose batch was not written is not here, so
    /// there can be fewer than `kg_files_processed`.
    pub processed_pages: Vec<String>,
    pub ontology_files_processed: usize,
    pub skipped_files: usize,
    pub errors: Vec<String>,
    pub duration: Duration,
    pub total_nodes: usize,
    pub total_edges: usize,
    /// Corpus-history versions opened by this sync (ADR-2022 P2).
    pub corpus_versions_opened: usize,
    /// Corpus-history versions closed by this sync (ADR-2022 P2).
    pub corpus_versions_closed: usize,
    /// SHA-256 of the corpus IRI triples the assert rebuild wrote, when it
    /// matched what `:assert` holds afterwards (ADR-2022 P4).
    pub assert_digest: Option<String>,
    /// Why this sync recorded no corpus history (kill switch, no or bad panel
    /// identity); `None` when it was recorded or no rebuild ran.
    pub corpus_history_not_recorded: Option<String>,
    /// Relation targets whose predicate is not in `crates/visionclaw-domain/data/relations.yaml`
    /// (ADR-2204 D1): quarantined, with no edge. The raw predicates are in
    /// `Quarantine::global()`.
    pub quarantined_relation_targets: u64,
    /// The public files that come out at one node, a group of paths for each such node; a
    /// `knowledge/` page and its `working/` twin are not named. Only one of a group is in the graph
    /// ([`crate::services::page_claims`]); renaming the others brings them in. Files that are held
    /// back are named in the server's log only.
    pub pages_sharing_a_node: Vec<Vec<String>>,
    /// Pages on the record of unpublished pages that no sync could ever read.
    pub unread_pages: usize,
    /// What the offline check of the approval stamps said of the published
    /// pages this sync stored (ADR-2267); `None` when the roster did not load.
    pub approvals: Option<ApprovalCounts>,
    /// Whether the store was emptied and built anew. What was made at run time is gone then.
    pub store_replaced: bool,
    /// Why this sync read every page and not only the changed ones; empty if it did not.
    pub every_page_read_because: Vec<&'static str>,
}

/// Node metadata key: the page's [`ApprovalState`] when a sync last read it.
/// The node's visibility governs it like every other key.
const APPROVAL_STATE_KEY: &str = "approval_state";

/// Published pages by [`ApprovalState`]. Held-back pages are not counted, so a
/// count cannot tell that one exists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct ApprovalCounts {
    pub approval_claimed: usize,
    pub approval_mismatch: usize,
    pub never_approved: usize,
    pub unconfirmed: usize,
}

impl ApprovalCounts {
    fn add(&mut self, state: ApprovalState) {
        *match state {
            ApprovalState::Claimed => &mut self.approval_claimed,
            ApprovalState::Mismatch => &mut self.approval_mismatch,
            ApprovalState::Never => &mut self.never_approved,
            ApprovalState::Unconfirmed => &mut self.unconfirmed,
        } += 1;
    }
}

/// Put the page's approval state on its node.
fn write_approval_state(
    node: &mut visionclaw_domain::models::node::Node,
    state: Option<ApprovalState>,
) {
    if let Some(state) = state {
        node.metadata
            .insert(APPROVAL_STATE_KEY.to_string(), state.as_str().to_string());
    }
}

/// Build a graph node directly from a canonical entity.
///
/// Label, IRIs and node type come from the entity — the page's frontmatter as
/// `vault_core` parsed it. `identity` is the page's §V1 vault identity, the
/// same `metadata_id` the plain path gives a page, so a class and the links
/// into it agree on one node.
fn build_node_from_entity(
    entity: &CanonicalEntity,
    identity: &str,
    id: u32,
    parser: &KnowledgeGraphParser,
) -> visionclaw_domain::models::node::Node {
    use visionclaw_domain::types::BinaryNodeData;

    let mut node = visionclaw_domain::models::node::Node {
        id,
        metadata_id: identity.to_string(),
        label: entity.display_label().to_string(),
        ..Default::default()
    };
    // Population policy: EntityKind is the discriminator — a declared
    // `type: Class|Property` is an `ontology_node`, `type: Individual` an
    // `owl_individual`. When a working-graph page and an ontology class share
    // an identity (the cross-graph join) the class wins: see
    // `SyncScope::yields_to_knowledge`.
    let node_type = entity.kind.as_node_type();
    node.node_type = Some(node_type.to_string());
    if matches!(
        entity.kind,
        EntityKind::OntologyClass | EntityKind::OntologyIndividual
    ) {
        node.owl_class_iri = entity.class_iri.clone();
    }
    node.metadata
        .insert("type".to_string(), node_type.to_string());
    if entity.public {
        node.metadata
            .insert("public".to_string(), "true".to_string());
    }
    if !entity.page_iri.is_empty() {
        node.metadata
            .insert("page_iri".to_string(), entity.page_iri.clone());
    }
    if let Some(ref iri) = entity.class_iri {
        node.metadata.insert("class_iri".to_string(), iri.clone());
    }
    if !entity.slug.is_empty() {
        node.metadata
            .insert("slug".to_string(), entity.slug.clone());
    }

    // Position: reuse existing if present, else random. Going through the
    // parser keeps the existing-positions cache as the single source of truth.
    let (x, y, z) = parser.get_position_public(id);
    node.data = BinaryNodeData {
        node_id: id,
        x,
        y,
        z,
        vx: 0.0,
        vy: 0.0,
        vz: 0.0,
    };
    node
}

/// The operator's sync-time switches (ADR-2192), stored in the quality gates
/// and read each time a sync (or the start-up reasoning load) runs, so a change
/// applies at the next sync or restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncSwitches {
    /// `qualityGates.ontologyReasoning`: run Whelk at start-up and after sync.
    pub ontology_reasoning: bool,
    /// `qualityGates.materialiseDomainRoots`: keep the domain root nodes.
    pub materialise_domain_roots: bool,
    /// `qualityGates.materialiseInferredEdges`: write inferred SubClassOf edges.
    pub materialise_inferred_edges: bool,
}

impl Default for SyncSwitches {
    /// Everything on: what the sync did before the switches existed.
    fn default() -> Self {
        Self {
            ontology_reasoning: true,
            materialise_domain_roots: true,
            materialise_inferred_edges: true,
        }
    }
}

impl SyncSwitches {
    /// Read the switches from a stored quality-gate document, key by key. A
    /// missing key, or no document, reads as on (the default). Each key is read
    /// on its own, so an unrelated field that no longer parses can never turn a
    /// stored `false` back on.
    pub fn from_quality_gates(gates: Option<&serde_json::Value>) -> Self {
        let flag = |key: &str| {
            gates
                .and_then(|g| g.get(key))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true)
        };
        Self {
            ontology_reasoning: flag("ontologyReasoning"),
            materialise_domain_roots: flag("materialiseDomainRoots"),
            materialise_inferred_edges: flag("materialiseInferredEdges"),
        }
    }

    /// Whether inferred edges are written this sync: they need the reasoner's
    /// closure, so reasoning off means none, whatever the edge switch says.
    pub fn writes_inferred_edges(&self) -> bool {
        self.ontology_reasoning && self.materialise_inferred_edges
    }
}

/// Ids of the stored edges the reasoner materialised (`inferred:true`), which a
/// sync removes when it is not writing inferred edges (ADR-2192).
pub(crate) fn stored_inferred_edge_ids(
    graph: &visionclaw_domain::models::graph::GraphData,
) -> Vec<String> {
    let mut ids: Vec<String> = graph
        .edges
        .iter()
        .filter(|e| mat::edge_is_inferred(e))
        .map(|e| e.id.clone())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// What one [`GitHubSyncService::reason_into_shared`] run produced, for the
/// post-sync tail that persists it and materialises edges.
pub struct SharedReasoning {
    /// Classes in the store when it was read.
    pub class_count: usize,
    /// The asserted axioms reasoned over, NarrativeGoldmine property hierarchy
    /// included.
    pub asserted_axioms: Vec<OwlAxiom>,
    /// The inferred closure now served by the shared engine.
    pub results: visionclaw_domain::ports::owl_types::InferenceResults,
}

pub struct GitHubSyncService {
    source: Arc<dyn CorpusSource>,
    /// The markdown mirror that follows the syncs, if this process keeps one.
    mirror: Option<MirrorPaths>,
    /// Whether the views of this process go by this service's record of unpublished pages.
    serves_views: bool,
    kg_parser: Arc<KnowledgeGraphParser>,
    kg_repo: Arc<dyn KnowledgeGraphRepository>,
    onto_repo: Arc<OxigraphOntologyRepository>,
    inference_engine: Arc<RwLock<WhelkInferenceEngine>>,
    sync_db: Arc<SqliteSettingsRepository>,
    /// The co-analysis store, if there is one: each sync erases from it (ADR-2280).
    candidates: Option<Arc<SqliteCandidateRepository>>,
    /// GPUManagerActor address for pushing post-sync semantic constraints to the
    /// live kernel (PRD-018 WS-3 / ADR-098). Set after the GPU actors spin up via
    /// `set_gpu_manager_addr`; `OnceLock` because the service is shared behind
    /// `Arc` and the address is not known at construction time. When unset (e.g.
    /// the `sync_github` CLI binary), the constraint dispatch is skipped.
    /// With it the numbers of the loaded graph's nodes, which the constraints name.
    gpu_manager_addr: OnceLock<(
        actix::Addr<crate::actors::gpu::gpu_manager_actor::GPUManagerActor>,
        crate::actors::node_numbers::NodeNumbers,
    )>,
}

impl GitHubSyncService {
    pub fn new(
        source: Arc<dyn CorpusSource>,
        kg_repo: Arc<dyn KnowledgeGraphRepository>,
        onto_repo: Arc<OxigraphOntologyRepository>,
        sync_db: Arc<SqliteSettingsRepository>,
        inference_engine: Arc<RwLock<WhelkInferenceEngine>>,
    ) -> Self {
        // `inference_engine` is the engine the ontology-agent routes read
        // (`OntologyQueryService`); `run_post_sync_reasoning` swaps each new
        // closure into it, so callers pass the shared handle, not a fresh one.
        Self {
            source,
            mirror: None,
            serves_views: false,
            kg_parser: Arc::new(KnowledgeGraphParser::new()),
            kg_repo,
            onto_repo,
            inference_engine,
            sync_db,
            candidates: None,
            gpu_manager_addr: OnceLock::new(),
        }
    }

    /// The sync service of the server: its mirror is the one the corpus of this
    /// process fills, if any. `candidates` is a parameter, so that no service of the server can
    /// be built without saying where the co-analysis store is.
    pub fn for_server(
        source: Arc<dyn CorpusSource>,
        kg_repo: Arc<dyn KnowledgeGraphRepository>,
        onto_repo: Arc<OxigraphOntologyRepository>,
        sync_db: Arc<SqliteSettingsRepository>,
        inference_engine: Arc<RwLock<WhelkInferenceEngine>>,
        candidates: Option<Arc<SqliteCandidateRepository>>,
    ) -> Self {
        Self::new(source, kg_repo, onto_repo, sync_db, inference_engine)
            .with_mirror(MirrorPaths::from_env())
            .with_candidates(candidates)
            .serving_views()
    }

    /// Let the views of this process go by the record of unpublished pages this service keeps.
    /// Until [`Self::load_withheld_names`] or a sync, they show links to visible pages only.
    pub fn serving_views(mut self) -> Self {
        self.serves_views = true;
        self
    }

    /// Bring `mirror` up to the corpus after each sync.
    pub fn with_mirror(mut self, mirror: Option<MirrorPaths>) -> Self {
        self.mirror = mirror;
        self
    }

    /// Erase from this co-analysis store after each sync, if there is one.
    pub fn with_candidates(mut self, store: Option<Arc<SqliteCandidateRepository>>) -> Self {
        self.candidates = store;
        self
    }

    /// The folder of the mirror's pages, if this service has a mirror.
    pub fn mirror_pages(&self) -> Option<&std::path::Path> {
        self.mirror.as_ref().map(|mirror| mirror.pages.as_path())
    }

    /// Of the pages the last sync recorded, those needed to judge the copy
    /// `file_name` in the mirror.
    pub async fn synced_pages_for(&self, file_name: &str) -> Result<SyncedPages, String> {
        let markers = self
            .sync_db
            .get_file_sha1s_ending(&SyncedPages::suffix_for(file_name))
            .await
            .map_err(|e| format!("SQLite query error: {}", e))?;
        Ok(self.synced(markers))
    }

    fn synced(&self, markers: std::collections::HashMap<String, String>) -> SyncedPages {
        SyncedPages {
            markers,
            base_paths: self.source.base_paths().to_vec(),
        }
    }

    /// Register the GPUManagerActor address so post-sync reasoning can push
    /// materialised OWL axioms to the live-kernel constraint buffer. Idempotent;
    /// the first set wins (the address is stable for the process lifetime).
    pub fn set_gpu_manager_addr(
        &self,
        addr: actix::Addr<crate::actors::gpu::gpu_manager_actor::GPUManagerActor>,
        numbers: crate::actors::node_numbers::NodeNumbers,
    ) {
        if self.gpu_manager_addr.set((addr, numbers)).is_err() {
            debug!("GitHubSyncService: GPUManagerActor address already set; ignoring");
        }
    }

    /// The stored sync-time switches (ADR-2192). Read from the global settings
    /// layer: a background sync has no owner scope, and the quality-gate PUT
    /// writes the global row.
    pub async fn sync_switches(&self) -> SyncSwitches {
        let gates =
            crate::actors::gpu::physics_restore::load_quality_gates_json(self.sync_db.as_ref())
                .await;
        SyncSwitches::from_quality_gates(gates.as_ref())
    }

    /// Synchronize graphs from GitHub — processes in batches with progress logging.
    pub async fn sync_graphs(&self) -> Result<SyncStatistics, String> {
        self.sync_graphs_with(false).await
    }

    /// Run a sync, optionally forcing a full clear + re-process of every file
    /// regardless of the SHA1 filter and the `FORCE_FULL_SYNC` env var. Used
    /// by the admin endpoint (`POST /api/admin/sync?force_full=true`) to
    /// rebuild the store from scratch without a container restart.
    pub async fn sync_graphs_with(
        &self,
        force_full_override: bool,
    ) -> Result<SyncStatistics, String> {
        // One at a time: of two at once, the one that read a page first could store
        // it last, and so publish again what the other had just withdrawn.
        let _turn = self.sync_db.sync_turn.lock().await;
        let result = self.sync_into_store(force_full_override).await;
        // A failed sync may have written most of its pages too.
        self.flush_store().await;
        result
    }

    /// Write the store's buffers to its tables. RocksDB replays its log when the store is opened,
    /// and keeps a log until every column family that wrote to it has been flushed. The small ones
    /// never fill a buffer, so without this the whole of a full sync (660 MB for 9,000 pages) was
    /// replayed at every start of the server. Safe only with the patched Oxigraph of ADR-2253.
    async fn flush_store(&self) {
        let store = Arc::clone(self.onto_repo.store());
        let started = Instant::now();
        match tokio::task::spawn_blocking(move || store.flush()).await {
            Ok(Ok(())) => info!("Store flushed in {:?}", started.elapsed()),
            Ok(Err(e)) => warn!("Store not flushed, the next start will be slow: {e}"),
            Err(e) => warn!("Store flush did not finish: {e}"),
        }
    }

    async fn sync_into_store(&self, force_full_override: bool) -> Result<SyncStatistics, String> {
        info!(
            "Starting corpus sync from {} (batch size: {})",
            self.source.describe(),
            BATCH_SIZE
        );
        let start_time = Instant::now();

        let mut stats = SyncStatistics {
            total_files: 0,
            kg_files_processed: 0,
            processed_pages: Vec::new(),
            ontology_files_processed: 0,
            skipped_files: 0,
            errors: Vec::new(),
            duration: Duration::from_secs(0),
            total_nodes: 0,
            total_edges: 0,
            corpus_versions_opened: 0,
            corpus_versions_closed: 0,
            assert_digest: None,
            corpus_history_not_recorded: None,
            quarantined_relation_targets: 0,
            pages_sharing_a_node: Vec::new(),
            approvals: None,
            store_replaced: false,
            every_page_read_because: Vec::new(),
            unread_pages: 0,
        };
        Quarantine::global().clear();

        let base_path_changed = self.detect_and_handle_base_path_change().await;

        let incomplete_before = self.source.incomplete_listings();
        let listed = match self.source.list_pages().await {
            Ok(files) => {
                info!("Found {} markdown files", files.len());
                files
            }
            Err(e) => {
                let error_msg = format!("Failed to list pages: {}", e);
                error!("{}", error_msg);
                stats.duration = start_time.elapsed();
                return Err(format!("Corpus sync failed: {}", error_msg));
            }
        };

        let listing_complete =
            !listed.is_empty() && self.source.incomplete_listings() == incomplete_before;

        // A listed file is a page only if it resolves to a §V1 identity: under
        // a configured base path and outside the vault furniture (`templates/`,
        // `bases/`, `assets/`, `journals/`, dot-folders). The local source
        // already declines to walk those folders; this is the one rule both
        // sources are held to, so a GitHub listing cannot smuggle a template in.
        let base_paths = self.source.base_paths().to_vec();
        let (mut files, no_pages): (Vec<CorpusPage>, Vec<CorpusPage>) =
            listed.into_iter().partition(|f| {
                let is_page =
                    visionclaw_domain::vault::page_name_from_repo_path(&f.path, &base_paths)
                        .is_some();
                if !is_page {
                    debug!("Skipping non-page file: {}", f.path);
                }
                is_page
            });
        info!(
            "{} markdown pages under base paths {:?}",
            files.len(),
            base_paths
        );

        let recorded = match self.get_existing_file_metadata().await {
            Ok(recorded) => recorded,
            Err(e) => {
                // Without them every file looks new: nodes would change hands, and a page that left
                // the corpus would not be missed.
                error!("Reading the recorded page markers failed: {}", e);
                return Err(format!("Corpus sync failed: recorded markers: {}", e));
            }
        };

        // Pages of an earlier sync that an incomplete listing left out. Nothing says that they are
        // gone, so they stay, and links and twins are judged as if they had been listed.
        let unlisted = if listing_complete {
            Vec::new()
        } else {
            unlisted_pages(&recorded, &files, &base_paths)
        };
        if !listing_complete {
            let note = format!(
                "incomplete listing: {} known page(s) it left out stay as they are; no page was \
                 removed for not being listed",
                unlisted.len()
            );
            warn!("Corpus sync: {note}");
            stats.errors.push(note);
        }

        // ADR-2040 §V1: build the vault index from the FULL listing, never the
        // changed subset — an incremental sync must still resolve links into
        // unchanged pages, or every one of them mints a phantom stub.
        let known_paths = || files.iter().map(|f| &f.path).chain(&unlisted);
        let vault_index =
            visionclaw_domain::vault::VaultIndex::from_identities(known_paths().filter_map(
                |path| visionclaw_domain::vault::page_name_from_repo_path(path, &base_paths),
            ));
        info!(
            "Vault index: {} page identities from {} files",
            vault_index.len(),
            files.len()
        );
        let vault_ctx = visionclaw_domain::vault::VaultContext::new(&vault_index, &base_paths);

        // The relation vocabulary: frontmatter relation key -> OWL property.
        // A source that cannot supply one still ingests pages and wikilinks
        // (and `public: true` alone publishes); a vocabulary that exists
        // but will not load stops the sync.
        let vocabulary = match self.source.vocabulary().await {
            Ok(Some(vocab)) => {
                info!(
                    "Vocabulary: {} relation keys drive typed edges",
                    vocab.relations.len()
                );
                Some(vocab)
            }
            Ok(None) => {
                warn!(
                    "No corpus vocabulary from this source — typed relation edges are not emitted"
                );
                None
            }
            Err(e) => {
                // Which key publishes a working page depends on the vocabulary
                // version, so a vocabulary that will not load stops the sync:
                // guessing a version could publish a page ontomark keeps private.
                error!("Corpus vocabulary failed to load: {}", e);
                stats.duration = start_time.elapsed();
                return Err(format!("Corpus sync failed: vocabulary: {}", e));
            }
        };
        // Reported, never enforced: a roster that will not load costs the
        // approval states of this sync and nothing else.
        let roster = match self.source.roster().await {
            Ok(roster) => Some(roster.unwrap_or_default()),
            Err(e) => {
                warn!("Corpus roster failed to load; approval states are not reported: {e}");
                None
            }
        };
        stats.approvals = roster.as_ref().map(|_| ApprovalCounts::default());
        let node_id = |path: &str| {
            let identity = vault_ctx.identity_of(path)?;
            Some(self.kg_parser.page_name_to_id(&identity))
        };
        let shared = page_claims::shared_nodes(known_paths().filter_map(|path| {
            Some(Claim {
                path: path.clone(),
                identity: vault_ctx.identity_of(path)?,
                node: node_id(path)?,
                stored: !base_path_changed && recorded.contains_key(path),
            })
        }));
        // The tokens stand for the paths in what readers get. A file listed for the first time gets
        // its own here.
        let paths: std::collections::BTreeSet<&String> =
            known_paths().chain(recorded.keys()).collect();
        let mut contested = std::collections::HashSet::new();
        let mut claimed = std::collections::HashSet::new();
        for id in paths.iter().filter_map(|path| node_id(path)) {
            if !claimed.insert(id) {
                contested.insert(id);
            }
        }
        let file_tokens = self
            .sync_db
            .file_tokens(paths.into_iter().cloned().collect())
            .await
            .map_err(|e| format!("Corpus sync failed: file tokens: {}", e))?;
        let gate = Gate {
            base_paths: &base_paths,
            vocabulary: vocabulary.as_ref(),
        };
        // From here on a file that gives way is not in the corpus: one that an earlier sync stored
        // is withdrawn like a deleted one, and it is read as a new one once it may have the node.
        let (gives_way, judged) = self
            .settle_shared_nodes(&shared, &files, listing_complete, gate, &mut stats)
            .await;
        let listed_pages = files.clone();
        files.retain(|f| !gives_way.contains(&f.path));
        stats.total_files = files.len();
        let jev_suggester = visionclaw_jev::ingest::Suggester::from_env();

        let stopped = self
            .sync_db
            .get_sync_config(FULL_SYNC_UNFINISHED_KEY)
            .await
            .map_err(|e| format!("Reading whether a full sync was stopped failed: {e}"))?;
        let unfinished = stopped.as_deref() == Some("1");
        let refill_unfinished = stopped.as_deref() == Some(REFILL_UNFINISHED);
        if unfinished {
            warn!("The last full sync did not finish, so this one is full");
        }
        let forced_by_env = std::env::var("FORCE_FULL_SYNC")
            .map(|v| v == "1" || v.to_lowercase() == "true")
            .unwrap_or(false);
        let force_full_sync =
            force_full_override || base_path_changed || unfinished || forced_by_env;
        // A store of another corpus is replaced in any case. Else a full sync replaces the store
        // only when it knows every page: what is cleared for an unlisted page does not come back.
        let replace_store = force_full_sync && (listing_complete || base_path_changed);
        if force_full_sync && !replace_store {
            warn!("Full sync over an incomplete listing: every listed page is read, the store is not cleared");
        }

        // Which pages are public is decided by the rule as well as by the page,
        // so a new rule re-reads every page. The store is NOT cleared for it:
        // a clear also drops governed classes and agent nodes.
        // The approval states follow the roster, so it is part of the rule: when a
        // key leaves it, the pages it approved are read again.
        let rule = format!(
            "{PUBLICATION_RULE};vocabulary={:?}{ROSTER_PART}",
            vocabulary.as_ref().map(|v| v.version)
        );
        let digest = roster.as_ref().map(|roster| roster.digest());
        // Recorded without a digest while the roster does not load, so that the
        // pages read meanwhile get their state once it does.
        let publication_rule = format!("{rule}{}", digest.as_deref().unwrap_or_default());
        let rule_changed = match self.sync_db.get_sync_config(PUBLICATION_RULE_KEY).await {
            Ok(stored) => match digest {
                Some(_) => stored.as_deref() != Some(publication_rule.as_str()),
                None => !stored.is_some_and(|stored| stored.starts_with(&rule)),
            },
            Err(e) => {
                warn!("Failed to read the recorded publication rule: {}", e);
                true
            }
        };
        // The names of the unpublished pages are known only once every page was read for them.
        let reach = match self.sync_db.withheld_reach().await {
            Ok(reach) => reach,
            Err(e) => {
                warn!("Failed to read the record of unpublished pages: {}", e);
                None
            }
        };
        // The nodes as they are before this sync writes: whose they were decides about their class.
        let before = if replace_store {
            Default::default()
        } else {
            self.kg_repo
                .load_graph()
                .await
                .map_err(|e| format!("Corpus sync failed: load_graph: {}", e))?
        };
        // The page markers outlive a graph store that is lost or was emptied by hand.
        let store_lost = !replace_store
            && !refill_unfinished
            && self
                .has_none_of_its_pages(&before, &files, &recorded, &node_id)
                .await?;
        let read_every_page = rule_changed || reach.is_none() || store_lost || refill_unfinished;
        stats.store_replaced = replace_store;
        stats.every_page_read_because = [
            (force_full_override, "a full sync was asked for"),
            (forced_by_env, "FORCE_FULL_SYNC is set"),
            (base_path_changed, "the corpus is another one"),
            (unfinished, "the last full sync was stopped"),
            (
                store_lost,
                "the graph store had none of the published pages",
            ),
            (
                refill_unfinished,
                "filling the graph store again was stopped",
            ),
            (
                rule_changed,
                "the publication rule, the vocabulary or the roster changed",
            ),
            (reach.is_none(), "the unpublished pages were not on record"),
        ]
        .into_iter()
        .filter_map(|(holds, why)| holds.then_some(why))
        .collect();
        let mut files_to_process = if force_full_sync || read_every_page {
            info!(
                "Processing all {} files, changed or not: {}",
                files.len(),
                stats.every_page_read_because.join("; ")
            );
            files.clone()
        } else {
            let filtered = changed_files(&files, &recorded);
            info!(
                "Processing {} changed files ({} unchanged)",
                filtered.len(),
                files.len() - filtered.len()
            );
            stats.skipped_files = files.len() - filtered.len();
            filtered
        };
        // Pages to read again when they are listed: their recorded marker is emptied.
        let mut read_again = Vec::new();
        if read_every_page || unfinished {
            // The rule is recorded as applied at the end, so the pages the listing left out are
            // judged by it too, read by their path. After a full sync that was stopped they may be
            // missing from the store, whatever their marker says.
            for path in &unlisted {
                match self.source.page_at(path) {
                    Some(page) => files_to_process.push(page),
                    None => read_again.push(path.clone()),
                }
            }
        }

        // Node ids with a `knowledge/` page behind them, from the FULL listing:
        // a `working/` twin yields to its knowledge page whichever batch
        // either lands in.
        let mut knowledge: std::collections::HashMap<u32, &String> = files
            .iter()
            .map(|f| &f.path)
            .chain(&unlisted)
            .filter(|path| is_knowledge_path(path))
            .filter_map(|path| Some((node_id(path)?, path)))
            .collect();
        // But not to one that is held back: the twin has the node then, and its changes count. A
        // knowledge page read in this sync is judged there.
        let reading: std::collections::HashSet<&str> =
            files_to_process.iter().map(|f| f.path.as_str()).collect();
        for twin in files_to_process
            .iter()
            .filter(|f| !is_knowledge_path(&f.path))
        {
            let Some(id) = node_id(&twin.path) else {
                continue;
            };
            let Some(path) = knowledge.get(&id) else {
                continue;
            };
            if !reading.contains(path.as_str())
                && self.is_admitted(path, &files, gate).await == Some(false)
            {
                knowledge.remove(&id);
            }
        }
        let knowledge_ids: std::collections::HashSet<u32> = knowledge.into_keys().collect();

        // One history read per sync, for the pages this sync builds (none when nothing changed).
        let history = if files_to_process.is_empty() {
            crate::services::corpus_source::HistoryMap::new()
        } else {
            self.source.page_history(&files_to_process).await
        };
        let read = std::sync::Mutex::default();
        let known_tokens: std::collections::HashSet<&str> =
            file_tokens.values().map(String::as_str).collect();
        let judged = std::sync::Mutex::new(judged);
        let scope = SyncScope {
            file_tokens: &file_tokens,
            known_tokens: &known_tokens,
            before: &before
                .nodes
                .iter()
                .filter(|node| node.owl_class_iri.is_some())
                .map(|node| (node.id, node))
                .collect(),
            contested: &contested,
            vault: vault_ctx,
            knowledge_ids: &knowledge_ids,
            vocabulary: vocabulary.as_ref(),
            jev: jev_suggester.as_ref(),
            history: &history,
            roster: roster.as_ref(),
            read: &read,
            judged: &judged,
        };

        // A page can be written before the private note it links to has been read. Until the names
        // are on record a view must not take the record for complete, also after a crash.
        if !files_to_process.is_empty() {
            self.sync_db
                .open_withheld()
                .await
                .map_err(|e| format!("record of unpublished pages: {}", e))?;
            self.load_withheld_names().await?;
        }

        // Clear the graph only on a full sync that knows every page. On an incremental sync (SHA1
        // filter narrowed the file list), existing data must remain — otherwise
        // an unchanged corpus leaves the store empty after the clear + no-op
        // batch loop, wiping out the previous good state.
        if replace_store {
            self.sync_db
                .set_sync_config(FULL_SYNC_UNFINISHED_KEY, "1")
                .await
                .map_err(|e| format!("Not emptying the store, noting it failed: {e}"))?;
            if let Err(e) = self.kg_repo.clear_graph().await {
                error!("Failed to clear graph before sync: {}", e);
                stats.errors.push(format!("clear_graph: {}", e));
            }
        } else if store_lost && !unfinished {
            // With the first page the store no longer looks lost.
            self.sync_db
                .set_sync_config(FULL_SYNC_UNFINISHED_KEY, REFILL_UNFINISHED)
                .await
                .map_err(|e| format!("Not filling the store, noting it failed: {e}"))?;
        }

        // Collect all deferred (cross-graph bridge) edges across every batch.
        // These reference nodes that may live in different batches, so we write
        // them in a final pass after every node is in the store.
        let mut deferred_edges: Vec<Edge> = Vec::new();
        // The gate's answer for every page read and stored this sync.
        let mut verdicts = PageVerdicts::new();

        for (batch_idx, batch) in files_to_process.chunks(BATCH_SIZE).enumerate() {
            let batch_start = Instant::now();
            info!(
                "Processing batch {}/{} ({} files)",
                batch_idx + 1,
                files_to_process.len().div_ceil(BATCH_SIZE),
                batch.len()
            );

            match self
                .process_batch_incremental(batch, &mut stats, &mut deferred_edges, scope)
                .await
            {
                Ok(batch_verdicts) => {
                    verdicts.extend(batch_verdicts);
                    info!(
                        "Batch {} completed in {:?}",
                        batch_idx + 1,
                        batch_start.elapsed()
                    );
                }
                Err(e) => {
                    error!("Batch {} failed: {}", batch_idx + 1, e);
                    stats.errors.push(format!("Batch {}: {}", batch_idx + 1, e));
                }
            }
        }

        // A page the gate now refuses, or that left the corpus, must not go on
        // being served from what an earlier sync stored.
        let vanished = if listing_complete {
            vanished_pages(&recorded, &files, &base_paths)
        } else {
            Vec::new()
        };
        let every_page_read = files_to_process
            .iter()
            .all(|f| verdicts.contains_key(&f.path));
        let forgotten = match Forgotten::among(&before.nodes, &known_tokens, &claimed) {
            found if found.gone.is_empty() => Vec::new(),
            found if !(listing_complete && every_page_read) => {
                found.left(&mut stats, "not every page was listed and read")
            }
            found if !every_base_lists(&files, &base_paths) => {
                found.left(&mut stats, "a base path lists no page")
            }
            found if found.gone.len() > found.claimed => {
                found.left(&mut stats, "they are more than the pages that are there")
            }
            found => {
                info!(
                    "{} node(s) of deleted pages were not on record",
                    found.gone.len()
                );
                found.gone
            }
        };
        // The names go on record first: a page taken out of the graph without them would be named
        // by every link to it.
        let left_out = self.source.files_left_out().await.map(|mut paths| {
            paths.extend(no_pages.into_iter().map(|f| f.path));
            paths
        });
        let aside = listed_pages.iter().filter(|f| gives_way.contains(&f.path));
        let on_record = self
            .record_withheld(
                files_to_process.iter().chain(aside),
                left_out.as_deref().unwrap_or(&[]),
                // The graph has no name of a file that gives way, whatever it had before.
                |path| reach.is_some() && recorded.contains_key(path) && !gives_way.contains(path),
                scope,
            )
            .await;
        if on_record.is_err() && self.serves_views {
            // A name may be missing that nobody can see is missing.
            visionclaw_domain::utils::withheld_names::forget_withheld_names();
        }
        let withdrawal = match &on_record {
            Ok(_) => {
                self.withdraw_held_back(
                    &files,
                    &unlisted,
                    &mut read_again,
                    (&vanished, &forgotten),
                    &verdicts,
                    &mut stats,
                    &mut deferred_edges,
                    scope,
                )
                .await
            }
            Err(e) => Err(e.clone()),
        };
        let withdrawn = match withdrawal {
            Ok(n) => {
                if n > 0 {
                    info!("Withdrew {} nodes whose page is held back or gone", n);
                }
                true
            }
            Err(e) => {
                error!("Withdrawing held-back pages failed");
                debug!("Withdrawing held-back pages failed: {}", e);
                stats
                    .errors
                    .push(format!("withdraw held-back pages: {}", e));
                false
            }
        };

        // Final pass: resolve deferred edges now that every authored node is
        // present. Wikilink stubs are no longer materialised, so a deferred
        // edge either (a) connects two authored nodes from different batches —
        // write it — or (b) points at a target no file authored (a dangling
        // wikilink). Dangling links contribute NO node and NO edge to the KG;
        // they fold into the physics weight signal instead: +mass per
        // referring page, plus a co-citation spring between pages that share
        // a dangling target (bounded by FANOUT_NODE_THRESHOLD referrers so the
        // pairwise expansion can't explode on hub targets like [[AI]]).
        if !deferred_edges.is_empty() {
            const WEIGHT_PER_FOLDED_LINK: f32 = 0.1;
            let relation_schema = RelationSchema::builtin();
            let cocite_weight = relation_schema.producer_weight(Producer::CoCitation);
            let cocite_threshold: usize = relation_schema.fanout_threshold();

            let graph_snapshot = match self.kg_repo.load_graph().await {
                Ok(g) => Some(g),
                Err(e) => {
                    error!("load_graph for deferred-edge resolution failed: {}", e);
                    stats.errors.push(format!("deferred resolution: {}", e));
                    None
                }
            };
            let existing: std::collections::HashSet<u32> = graph_snapshot
                .as_ref()
                .map(|g| g.nodes.iter().map(|n| n.id).collect())
                .unwrap_or_default();

            let (resolvable, dangling): (Vec<Edge>, Vec<Edge>) = deferred_edges
                .drain(..)
                .partition(|e| existing.contains(&e.source) && existing.contains(&e.target));

            info!(
                "Deferred edge resolution: {} resolvable, {} dangling (folded to weights)",
                resolvable.len(),
                dangling.len()
            );

            if !resolvable.is_empty() {
                match self.kg_repo.batch_add_edges(resolvable).await {
                    Ok(ids) => {
                        info!("Successfully wrote {} deferred edges", ids.len());
                        stats.total_edges += ids.len();
                    }
                    Err(e) => {
                        error!("Deferred edges failed: {}", e);
                        stats.errors.push(format!("deferred edges: {}", e));
                    }
                }
            }

            if !dangling.is_empty() {
                // Group referrers by the missing endpoint.
                let mut referrers: std::collections::HashMap<u32, Vec<u32>> =
                    std::collections::HashMap::new();
                for edge in &dangling {
                    let (missing, real) = if existing.contains(&edge.source) {
                        (edge.target, edge.source)
                    } else if existing.contains(&edge.target) {
                        (edge.source, edge.target)
                    } else {
                        continue; // both endpoints missing — nothing to fold onto
                    };
                    referrers.entry(missing).or_default().push(real);
                }

                let mut weight_bonus: std::collections::HashMap<u32, f32> =
                    std::collections::HashMap::new();
                let mut cocite: CociteSprings = std::collections::HashMap::new();
                for (&target, refs) in &referrers {
                    for &n in refs {
                        *weight_bonus.entry(n).or_insert(0.0) += WEIGHT_PER_FOLDED_LINK;
                    }
                    if relation_schema.admits_cocitation_at(refs.len(), cocite_threshold) {
                        for i in 0..refs.len() {
                            for j in (i + 1)..refs.len() {
                                if refs[i] == refs[j] {
                                    continue;
                                }
                                let key = if refs[i] < refs[j] {
                                    (refs[i], refs[j])
                                } else {
                                    (refs[j], refs[i])
                                };
                                let slot = cocite.entry(key).or_insert((0.0, Vec::new()));
                                slot.0 += cocite_weight;
                                slot.1.push((target, refs.len()));
                            }
                        }
                    }
                }

                if !cocite.is_empty() {
                    let cocite_edges: Vec<Edge> = cocite
                        .into_iter()
                        .map(|((a, b), (w, targets))| Edge {
                            id: format!("{}_{}_cocite", a, b),
                            source: a,
                            target: b,
                            weight: w,
                            edge_type: Some("co_citation".to_string()),
                            owl_property_iri: None,
                            metadata: Some(cocite_metadata(targets)),
                            provenance: Some(
                                visionclaw_domain::models::edge::EdgeProvenance::Derived,
                            ),
                        })
                        .collect();
                    let n_cocite = cocite_edges.len();
                    match self.kg_repo.batch_add_edges(cocite_edges).await {
                        Ok(ids) => {
                            info!(
                                "Wrote {} co-citation springs from dangling wikilinks",
                                ids.len()
                            );
                            stats.total_edges += ids.len();
                        }
                        Err(e) => {
                            warn!(
                                "Co-citation spring write failed (non-fatal, {} edges): {}",
                                n_cocite, e
                            );
                            stats.errors.push(format!("cocite_edges: {}", e));
                        }
                    }
                }

                if !weight_bonus.is_empty() {
                    if let Some(ref g) = graph_snapshot {
                        let updated: Vec<visionclaw_domain::models::node::Node> = g
                            .nodes
                            .iter()
                            .filter_map(|n| {
                                weight_bonus.get(&n.id).map(|bonus| {
                                    let mut node = n.clone();
                                    node.weight = Some(node.weight.unwrap_or(1.0) + bonus);
                                    node
                                })
                            })
                            .collect();
                        let n_rw = updated.len();
                        if !updated.is_empty() {
                            if let Err(e) = self.kg_repo.batch_update_nodes(updated).await {
                                warn!("Dangling-link mass nuance failed (non-fatal): {}", e);
                                stats.errors.push(format!("weight_nuance: {}", e));
                            } else {
                                info!("Re-weighted {} pages from dangling wikilinks", n_rw);
                            }
                        }
                    }
                }
            }
        }

        // The operator's sync-time switches (ADR-2192), read once per sync.
        let switches = self.sync_switches().await;
        info!("Sync switches: {:?}", switches);

        // Reconcile domain root nodes and their `domain_member` spokes (purged
        // when the switch is off).
        match self
            .materialise_domain_roots(&mut stats, switches.materialise_domain_roots)
            .await
        {
            Ok(n) => info!("Materialised {} domain root nodes with edges", n),
            Err(e) => {
                warn!("Domain root materialisation failed (non-fatal): {}", e);
                stats.errors.push(format!("domain_roots: {}", e));
            }
        }

        // Post-sync: fold low-fan-out wikilink stubs into weights + springs.
        match self.fold_low_fanout_stubs(&mut stats).await {
            Ok(n) => info!("Folded {} low-fan-out linked_page stub nodes", n),
            Err(e) => {
                warn!("Low-fan-out stub fold failed (non-fatal): {}", e);
                stats.errors.push(format!("fold_stubs: {}", e));
            }
        }

        // Rebuild the OWL **assert** graph (`urn:ngm:graph:ontology:assert`)
        // from the freshly-synced corpus BEFORE reasoning. `run_post_sync_reasoning`
        // → `onto_repo.get_classes()` (→ `list_owl_classes()`) reads the assert
        // graph, so the rebuild must land first for Whelk + the conflict gate to
        // see the clean current classes rather than the stale historical load.
        // The CLEAR+INSERT is a full corpus replace, so it runs only on an operator-driven full
        // sync; the CLEAR-vs-decision-provenance tradeoff is documented on `rebuild_assert_graph`.
        // An ordinary sync adds the corpus classes the store was never given, and removes nothing.
        if replace_store {
            match self.rebuild_assert_graph(&mut stats).await {
                Ok(n) => info!("Rebuilt assert graph from {} ontology class nodes", n),
                Err(e) => {
                    warn!("Assert-graph rebuild failed (non-fatal): {}", e);
                    stats.errors.push(format!("assert_rebuild: {}", e));
                }
            }
        } else if let Err(e) = self.add_new_corpus_classes(&mut stats).await {
            warn!("Adding the corpus classes failed (non-fatal): {}", e);
            stats.errors.push(format!("assert_new_classes: {}", e));
        }

        // Post-sync: run Whelk EL++ reasoning over the full ontology graph.
        match self
            .run_post_sync_reasoning(&mut stats, switches, listing_complete)
            .await
        {
            Ok(inferred) => info!("Post-sync reasoning produced {} inferred edges", inferred),
            Err(e) => {
                warn!("Post-sync reasoning failed (non-fatal): {}", e);
                stats.errors.push(format!("reasoning: {}", e));
            }
        }

        // Record the outcome last, and only what happened: a page that was not
        // read or stored gets an empty marker, so the next sync reads it again.
        // After a failed withdrawal nothing is recorded, so all of it repeats.
        if withdrawn {
            let marks: Vec<(String, String)> = files_to_process
                .iter()
                .map(|f| {
                    let marker = verdicts
                        .contains_key(&f.path)
                        .then(|| f.change_marker.clone());
                    (f.path.clone(), marker.unwrap_or_default())
                })
                .chain(read_again.into_iter().map(|path| (path, String::new())))
                .collect();
            if let Err(e) = self
                .record_outcome(&marks, &vanished, &publication_rule)
                .await
            {
                warn!("Failed to record the sync outcome: {}", e);
                stats.errors.push(format!("record outcome: {}", e));
            } else {
                let read = std::mem::take(&mut *read.lock().unwrap_or_else(|e| e.into_inner()));
                self.update_mirror(&recorded, listing_complete, &verdicts, &read)
                    .await;
                let listed = match &left_out {
                    Ok(paths) if listing_complete => {
                        Some((listed_pages.as_slice(), paths.as_slice()))
                    }
                    Ok(_) => None,
                    Err(e) => {
                        warn!("The record of unpublished pages stays incomplete: {}", e);
                        None
                    }
                };
                if let Err(e) = self
                    .settle_withheld(&on_record.unwrap_or_default(), listed, reach, scope)
                    .await
                {
                    warn!("Failed to settle the record of unpublished pages: {}", e);
                    stats.errors.push(format!("unpublished pages: {}", e));
                }
            }
        } else if self.mirror.is_some() {
            warn!("The markdown mirror was not updated: withdrawing pages from the graph failed");
        }

        // Also after a failed withdrawal: a page judged private must not wait for the next sync.
        // The names are only collected if there is a store.
        if let Some(store) = self.candidates.as_deref() {
            // The same rule by which the graph drops nodes: a base path without a page may not be
            // mounted. The nodes come back with it, the verdicts would not.
            let tells = listing_complete && every_base_lists(&listed_pages, &base_paths);
            let still_there = tells.then(|| {
                let listed = listed_pages.iter().map(|f| f.path.as_str());
                candidate_erasure::names_still_there(listed, &base_paths)
            });
            let before = (&recorded, vanished.as_slice());
            let erased = self
                .erase_candidates(store, scope, before, still_there, &mut stats)
                .await;
            // A sync that could not see the corpus has found nothing out.
            if erased && listing_complete && !listed_pages.is_empty() {
                store.mark_checked();
            }
        }

        // ADR-114 seed leg (deliverable 2 — the trigger). When the ontology
        // corpus changed this sync, (re-)condense per-class summaries into the
        // RuVector `ontology-classes` namespace and fire
        // `ClassSummaryIndexRefreshed{changed_count}`. Config-gated, default-OFF
        // (`ONTOLOGY_CLASS_INDEX_ENABLED`), and fully fail-open — a failure here
        // never taints the sync result.
        let ontology_changed = stats.ontology_files_processed > 0;
        if ontology_changed {
            match self.onto_repo.list_owl_classes().await {
                Ok(classes) => {
                    let _ = crate::services::ontology_class_index::maybe_refresh_after_sync(
                        ontology_changed,
                        &classes,
                    )
                    .await;
                }
                Err(e) => {
                    // Only a warning: the seed leg is a derived projection; a
                    // failure to list classes must not fail the sync.
                    debug!(
                        "[class-index] skipped refresh — list_owl_classes failed: {}",
                        e
                    );
                }
            }
        }

        match self.sync_db.withheld_pages().await {
            Ok(record) => stats.unread_pages = withheld_pages::unread(&record),
            Err(e) => stats.errors.push(format!("unpublished pages: {}", e)),
        }
        if stats.unread_pages > 0 {
            warn!(
                "{} page(s) could never be read: until they can, links to pages nobody can see are \
                 left out of every view",
                stats.unread_pages
            );
        }
        stats.quarantined_relation_targets = Quarantine::global().total();
        if stats.quarantined_relation_targets > 0 {
            warn!(
                "{} relation target(s) quarantined across {} unknown predicate(s): {:?}",
                stats.quarantined_relation_targets,
                Quarantine::global().snapshot().len(),
                Quarantine::global().snapshot()
            );
        }
        stats.duration = start_time.elapsed();
        info!(
            "Sync complete: {} nodes, {} edges in {:?}",
            stats.total_nodes, stats.total_edges, stats.duration
        );

        Ok(stats)
    }

    /// Post-sync: fold low-fan-out wikilink stubs out of the rendered graph.
    ///
    /// `ensure_stub_from_link` materialises a `linked_page` node for every
    /// outbound wikilink target lacking an authored page. Targets cited by only
    /// a handful of pages add no navigable structure — a degree-1 stub cannot
    /// cluster anything (it touches one page), and a low-degree stub is cheaper
    /// expressed as coupling between its referrers than as a body in the graph.
    /// Rather than render these as nodes, this pass folds their signal back into
    /// the real graph:
    ///
    ///   * every page that referenced a folded target gains weight (mass
    ///     nuance), so heavily-cross-referencing pages stay denser in layout;
    ///   * a target cited by ≥2 pages contributes a co-citation spring between
    ///     those pages (bibliographic coupling), so a shared rare concept still
    ///     pulls related pages together — without occupying a node.
    ///
    /// Authored pages, ontology stubs (`owl_class`/`owl_individual`), and
    /// `linked_page` hubs whose fan-out reaches `FANOUT_NODE_THRESHOLD` are left
    /// intact: for a high-degree hub the star (1 node, d edges) is far cheaper
    /// than the co-citation clique (d·(d-1)/2 edges) it would expand into, so
    /// the node *is* the efficient encoding above the threshold.
    ///
    /// `FANOUT_NODE_THRESHOLD` (env, default 3): stubs with global fan-out
    /// strictly below this are folded; ≥ this are kept as hubs. Returns the
    /// number of stub nodes folded out.
    async fn fold_low_fanout_stubs(&self, stats: &mut SyncStatistics) -> Result<usize, String> {
        const WEIGHT_PER_FOLDED_LINK: f32 = 0.1;
        let relation_schema = RelationSchema::builtin();
        let cocite_weight = relation_schema.producer_weight(Producer::CoCitation);
        let threshold: usize = relation_schema.fanout_threshold();

        let graph = self
            .kg_repo
            .load_graph()
            .await
            .map_err(|e| format!("load_graph: {}", e))?;

        // A stub's degree == its global fan-out (all its edges are inbound
        // source→stub references aggregated across every batch).
        let mut degree: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
        for edge in &graph.edges {
            *degree.entry(edge.source).or_insert(0) += 1;
            *degree.entry(edge.target).or_insert(0) += 1;
        }

        let fold_ids: std::collections::HashSet<u32> = graph
            .nodes
            .iter()
            .filter(|n| n.node_type.as_deref() == Some("linked_page"))
            .filter(|n| {
                relation_schema
                    .admits_cocitation_at(degree.get(&n.id).copied().unwrap_or(0), threshold)
            })
            .map(|n| n.id)
            .collect();

        if fold_ids.is_empty() {
            return Ok(0);
        }

        // Map each folded stub to the real nodes that referenced it, and gather
        // every star edge incident to a folded stub for removal.
        let mut referrers: std::collections::HashMap<u32, Vec<u32>> =
            std::collections::HashMap::new();
        let mut remove_edge_ids: Vec<String> = Vec::new();
        for edge in &graph.edges {
            let (stub, other) = if fold_ids.contains(&edge.target) {
                (edge.target, edge.source)
            } else if fold_ids.contains(&edge.source) {
                (edge.source, edge.target)
            } else {
                continue;
            };
            remove_edge_ids.push(edge.id.clone());
            // A non-folded referrer is a real page/ontology node; only those
            // carry the folded signal (skip stub↔stub edges).
            if !fold_ids.contains(&other) {
                referrers.entry(stub).or_default().push(other);
            }
        }

        // (a) Mass nuance per referring page; (b) co-citation springs between
        // pages that shared a folded target. `refs` is tiny (≤ threshold), so
        // the pairwise expansion is bounded.
        let mut weight_bonus: std::collections::HashMap<u32, f32> =
            std::collections::HashMap::new();
        let mut cocite: CociteSprings = std::collections::HashMap::new();
        for (&stub, refs) in &referrers {
            for &n in refs {
                *weight_bonus.entry(n).or_insert(0.0) += WEIGHT_PER_FOLDED_LINK;
            }
            for i in 0..refs.len() {
                for j in (i + 1)..refs.len() {
                    if refs[i] == refs[j] {
                        continue;
                    }
                    let key = if refs[i] < refs[j] {
                        (refs[i], refs[j])
                    } else {
                        (refs[j], refs[i])
                    };
                    let slot = cocite.entry(key).or_insert((0.0, Vec::new()));
                    slot.0 += cocite_weight;
                    slot.1.push((stub, refs.len()));
                }
            }
        }

        // Remove the star edges into folded stubs.
        if !remove_edge_ids.is_empty() {
            let n_edges = remove_edge_ids.len();
            self.kg_repo
                .batch_remove_edges(remove_edge_ids)
                .await
                .map_err(|e| format!("batch_remove_edges: {}", e))?;
            stats.total_edges = stats.total_edges.saturating_sub(n_edges);
        }

        // Remove the folded stub nodes.
        let fold_node_ids: Vec<u32> = fold_ids.iter().copied().collect();
        let n_nodes = fold_node_ids.len();
        self.kg_repo
            .batch_remove_nodes(fold_node_ids)
            .await
            .map_err(|e| format!("batch_remove_nodes: {}", e))?;
        stats.total_nodes = stats.total_nodes.saturating_sub(n_nodes);

        // Add co-citation springs (deduped; weight accumulated across every
        // folded target two pages shared).
        let n_cocite = cocite.len();
        if !cocite.is_empty() {
            let cocite_edges: Vec<Edge> = cocite
                .into_iter()
                .map(|((a, b), (w, targets))| Edge {
                    id: format!("{}_{}_cocite", a, b),
                    source: a,
                    target: b,
                    weight: w,
                    edge_type: Some("co_citation".to_string()),
                    owl_property_iri: None,
                    metadata: Some(cocite_metadata(targets)),
                    provenance: Some(visionclaw_domain::models::edge::EdgeProvenance::Derived),
                })
                .collect();
            match self.kg_repo.batch_add_edges(cocite_edges).await {
                Ok(ids) => stats.total_edges += ids.len(),
                Err(e) => {
                    warn!("Co-citation spring write failed (non-fatal): {}", e);
                    stats.errors.push(format!("cocite_edges: {}", e));
                }
            }
        }

        // Apply mass nuance to the referring pages that survived the fold.
        let n_reweighted = weight_bonus.len();
        if !weight_bonus.is_empty() {
            let updated: Vec<visionclaw_domain::models::node::Node> = graph
                .nodes
                .iter()
                .filter(|n| !fold_ids.contains(&n.id))
                .filter_map(|n| {
                    weight_bonus.get(&n.id).map(|bonus| {
                        let mut node = n.clone();
                        node.weight = Some(node.weight.unwrap_or(1.0) + bonus);
                        node
                    })
                })
                .collect();
            if !updated.is_empty() {
                if let Err(e) = self.kg_repo.batch_update_nodes(updated).await {
                    warn!("Mass-nuance node update failed (non-fatal): {}", e);
                    stats.errors.push(format!("weight_nuance: {}", e));
                }
            }
        }

        info!(
            "Folded {} low-fan-out linked_page stubs (threshold {}): +{} co-citation springs, {} pages re-weighted",
            n_nodes, threshold, n_cocite, n_reweighted
        );

        Ok(n_nodes)
    }

    /// Create navigation root nodes for the eight NarrativeGoldmine domains and
    /// hierarchical edges from each node whose `group` matches a domain.
    async fn materialise_domain_roots(
        &self,
        stats: &mut SyncStatistics,
        enabled: bool,
    ) -> Result<usize, String> {
        let graph = self
            .kg_repo
            .load_graph()
            .await
            .map_err(|e| format!("load_graph: {}", e))?;

        let plan = plan_domain_roots(&graph, enabled);
        if plan.is_noop() {
            return Ok(plan.live_roots);
        }

        // Order matters only for readability of the store between steps: the
        // reconciliation is idempotent, so a partial failure is repaired by
        // the next sync re-planning from whatever state it left.
        if !plan.edges_to_remove.is_empty() {
            self.kg_repo
                .batch_remove_edges(plan.edges_to_remove.clone())
                .await
                .map_err(|e| format!("remove stale domain spokes: {}", e))?;
        }
        if !plan.nodes_to_remove.is_empty() {
            self.kg_repo
                .batch_remove_nodes(plan.nodes_to_remove.clone())
                .await
                .map_err(|e| format!("remove stale domain roots: {}", e))?;
        }
        if !plan.roots_to_write.is_empty() {
            self.kg_repo
                .batch_add_nodes(plan.roots_to_write.clone())
                .await
                .map_err(|e| format!("batch_add_nodes domain roots: {}", e))?;
        }
        if !plan.edges_to_add.is_empty() {
            let ids = self
                .kg_repo
                .batch_add_edges(plan.edges_to_add.clone())
                .await
                .map_err(|e| format!("write domain spokes: {}", e))?;
            stats.total_edges += ids.len();
        }

        info!(
            "Domain roots reconciled: {} live roots ({} written), {} stale nodes purged, \
             {} spokes removed, {} spokes added",
            plan.live_roots,
            plan.roots_to_write.len(),
            plan.nodes_to_remove.len(),
            plan.edges_to_remove.len(),
            plan.edges_to_add.len()
        );
        stats.total_nodes += plan.roots_to_write.len();
        Ok(plan.live_roots)
    }

    /// Rebuild the Oxigraph OWL **assert** graph (`urn:ngm:graph:ontology:assert`)
    /// from the freshly-synced knowledge-graph nodes.
    ///
    /// ROOT-CAUSE FIX: the per-file ingest builds KG nodes WITH `owl_class_iri`
    /// set (and even classifies ontology nodes via `is_ontology`), but the sync
    /// only ever *read* the assert graph (`get_classes` → Whelk load) and never
    /// wrote it back. So the assert graph stayed frozen on a stale historical
    /// load carrying duplicate concepts, and the conflict gate
    /// (`onto_repo.list_owl_classes()`) kept flagging conflicts that no longer
    /// exist in the corpus. This collects the ontology class nodes — those
    /// stamped with a declared ontology type — plus the class↔class edges into a
    /// `GraphData` and calls `onto_repo.save_ontology_graph`, whose atomic
    /// `CLEAR GRAPH <assert> ; INSERT DATA {…}` rebuilds the assert graph from
    /// the current corpus (dropping the stale duplicates).
    ///
    /// Reuses the already-synced state via `kg_repo.load_graph()` — it does NOT
    /// re-fetch from GitHub. The node set is filtered to ontology classes only,
    /// never the whole KG (which includes plain page / agent / linked_page nodes).
    ///
    /// GATING: the caller invokes this on a full sync only, and not when the
    /// listing was incomplete. The CLEAR is a
    /// full corpus replace — correct as a full rebuild, but deliberately scoped
    /// to the operator-driven full-sync path. An ordinary sync uses
    /// [`Self::add_new_corpus_classes`], which removes nothing.
    ///
    /// CLEAR-vs-decision-provenance tradeoff: `save_ontology_graph`'s CLEAR wipes
    /// the ENTIRE assert graph, including any OWL classes/axioms added at runtime
    /// via the governed write door (`add_owl_class` / `add_axiom`,
    /// `application/ontology/directives.rs`). This is acceptable for a corpus
    /// rebuild because:
    ///   • Decision *provenance* (the append-only audit trail) lives in a
    ///     SEPARATE named graph — `urn:ngm:graph:provenance` (GRAPH_PROVENANCE) —
    ///     which this CLEAR does NOT touch. Decision history is preserved.
    ///   • Whelk-*inferred* axioms live in `urn:ngm:graph:ontology:inferred`
    ///     (GRAPH_ONTOLOGY_INFERRED), also untouched by this CLEAR.
    ///   • A `force_full` is an explicit operator "reload from source of truth";
    ///     a governed class enrichment meant to persist is expected to be
    ///     promoted back into the corpus (the visionGraph vault), from which this rebuild
    ///     re-derives it.
    /// This is purely the corpus-ingestion writer; the governed propose /
    /// decision write path is a DIFFERENT writer to the same graph and is NOT
    /// touched here. `save_ontology_graph` itself is left unchanged.
    async fn rebuild_assert_graph(&self, stats: &mut SyncStatistics) -> Result<usize, String> {
        let Some(ontology_graph) = self.corpus_ontology_graph().await? else {
            return Ok(0);
        };
        let count = ontology_graph.nodes.len();

        info!(
            "Rebuilding assert graph <{}>: {} ontology classes, {} class-relation edges (atomic CLEAR+INSERT)",
            GRAPH_ONTOLOGY,
            ontology_graph.nodes.len(),
            ontology_graph.edges.len()
        );

        self.onto_repo
            .rebuild_from_corpus(&ontology_graph)
            .await
            .map_err(|e| format!("rebuild_from_corpus: {}", e))?;

        // Honest reporting: count of ontology class nodes written to the assert
        // graph (was initialised 0 and never incremented before this fix).
        stats.ontology_files_processed += count;

        // ADR-050 read-half: the CLEAR+INSERT above rebuilds the assert graph from
        // the corpus CLASSES only (ontology-typed pages), which erases any
        // runtime decision-record instances (`dl:DecisionRecord`, a prov:Activity
        // individual with no owl_class_iri). Re-derive them from the elevated
        // decision pages in the corpus so a force_full preserves the decisions the
        // corpus contains (and only those) — the intended durability-through-resync
        // semantics. Non-fatal: a decision read-half failure never fails the class
        // rebuild.
        let decisions = match self.rematerialise_decisions().await {
            Ok(n) => n,
            Err(e) => {
                warn!("[DecisionElevation] read-half re-materialise failed (non-fatal): {e}");
                0
            }
        };
        stats.ontology_files_processed += decisions;

        // ADR-2022: check the rebuild landed (P4) and record what changed in the
        // append-only provenance graph (P2). Both are non-fatal.
        self.verify_and_record_corpus_history(ontology_graph, stats)
            .await;
        Ok(count + decisions)
    }

    /// The ontology pages of the synced corpus and the relations between them, or `None` if it has
    /// none.
    async fn corpus_ontology_graph(
        &self,
    ) -> Result<Option<visionclaw_domain::models::graph::GraphData>, String> {
        let graph = self
            .kg_repo
            .load_graph()
            .await
            .map_err(|e| format!("load_graph for the corpus classes: {}", e))?;

        // Ontology nodes only — pages that DECLARED themselves ontology in
        // `knowledge/` (PRD-sovereign-corpus Q16). `owl_class_iri.is_some()` is
        // NOT that test: the per-file ingest sets it on any node whose IRI looks
        // ontological, so a public `working/` Episode that mints an IRI was
        // being shipped to Whelk as a class. The declaration is the frontmatter
        // `type`, stamped by `mark_ontology_type` at ingest.
        let onto_nodes: Vec<visionclaw_domain::models::node::Node> = graph
            .nodes
            .iter()
            .filter(|n| n.metadata.contains_key(ONTOLOGY_TYPE_KEY))
            .cloned()
            .collect();

        if onto_nodes.is_empty() {
            info!(
                "No ontology-typed ({}) nodes in KG — assert graph left as it is",
                ONTOLOGY_TYPE_KEY
            );
            return Ok(None);
        }

        // Keep only edges whose BOTH endpoints are ontology class nodes, so the
        // rebuilt assert graph carries the class↔class relations (subClassOf,
        // hasPart, requires, …) and drops KG-page bridges. save_ontology_graph
        // already skips edges whose endpoints aren't in the node set; we
        // pre-filter to keep the INSERT tight.
        let onto_ids: std::collections::HashSet<u32> = onto_nodes.iter().map(|n| n.id).collect();
        let onto_edges: Vec<Edge> = graph
            .edges
            .iter()
            .filter(|e| onto_ids.contains(&e.source) && onto_ids.contains(&e.target))
            .cloned()
            .collect();

        Ok(Some(visionclaw_domain::models::graph::GraphData {
            nodes: onto_nodes,
            edges: onto_edges,
            metadata: Default::default(),
            id_to_metadata: std::collections::HashMap::new(),
            numbering: 0,
        }))
    }

    /// Give the store the corpus classes it was never given: all of them on a new install, later
    /// those of new pages and of pages an earlier sync could not read. Classes, properties and
    /// axioms added at runtime stay, and a class someone deleted is not brought back. The corpus
    /// history is not recorded here: it describes a full replace.
    async fn add_new_corpus_classes(&self, stats: &mut SyncStatistics) -> Result<(), String> {
        let Some(ontology_graph) = self.corpus_ontology_graph().await? else {
            return Ok(());
        };
        let added = self
            .onto_repo
            .add_new_corpus_classes(&ontology_graph)
            .await
            .map_err(|e| format!("corpus classes: {}", e))?;
        if added.classes > 0 {
            info!(
                "Added {} of the {} corpus classes to the assert graph",
                added.classes,
                ontology_graph.nodes.len()
            );
        }
        stats.ontology_files_processed += added.classes;
        // A new install lacks the decision records of the corpus too.
        if added.first {
            match self.rematerialise_decisions().await {
                Ok(n) => stats.ontology_files_processed += n,
                Err(e) => {
                    warn!("[DecisionElevation] read-half re-materialise failed (non-fatal): {e}")
                }
            }
        }
        Ok(())
    }

    /// ADR-2022 P4 then P2 after the assert rebuild; see
    /// [`crate::services::corpus_history::verify_and_record`]. Non-fatal.
    async fn verify_and_record_corpus_history(
        &self,
        ontology_graph: visionclaw_domain::models::graph::GraphData,
        stats: &mut SyncStatistics,
    ) {
        use crate::services::corpus_history as ch;
        let store = self.onto_repo.store().clone();
        let agent = ch::resolve_corpus_agent();
        let now = chrono::Utc::now();
        let outcome = tokio::task::spawn_blocking(move || {
            ch::verify_and_record(&store, &ontology_graph, &agent, now)
        })
        .await;

        match outcome {
            Ok(report) => {
                match &report.assert_digest {
                    Some(d) => info!("[CorpusHistory] assert digest {d} matches the rebuild"),
                    None => warn!("[CorpusHistory] assert digest did not match the rebuild"),
                }
                match &report.not_recorded_reason {
                    None => info!(
                        "[CorpusHistory] recorded: versions opened {}, closed {}",
                        report.opened, report.closed
                    ),
                    Some(why) => warn!("[CorpusHistory] history NOT recorded: {why}"),
                }
                for e in &report.errors {
                    warn!("[CorpusHistory] {e}");
                }
                stats.assert_digest = report.assert_digest;
                stats.corpus_versions_opened += report.opened;
                stats.corpus_versions_closed += report.closed;
                stats.corpus_history_not_recorded = report.not_recorded_reason;
                stats.errors.extend(report.errors);
            }
            Err(e) => {
                warn!("[CorpusHistory] task failed (non-fatal): {e}");
                stats.errors.push(format!("corpus_history: {e}"));
            }
        }
    }

    /// ADR-050 read-half: re-derive `dl:DecisionRecord` instances from the corpus
    /// into `urn:ngm:graph:ontology:assert` after the class CLEAR+INSERT.
    ///
    /// Lists the elevated decision pages under [`DECISIONS_DIR`] (a fresh corpus
    /// has none → returns 0), recognises each `dl:DecisionRecord` json-ld block
    /// via the shared parser node-typing ([`decision_page_quads_logged`]), and
    /// inserts the asserted decision quads (type memberships + direct causal
    /// edges) AFTER `save_ontology_graph`'s CLEAR so the rebuild does not wipe
    /// them. Attribution is deliberately NOT re-materialised here — the signed
    /// PROV-O attribution stays in the `:provenance` graph (ADR-049); the corpus
    /// page carries only the summary. Returns the count of decision records
    /// re-derived (honest reporting).
    async fn rematerialise_decisions(&self) -> Result<usize, String> {
        let files = match self.source.list_pages_under(DECISIONS_DIR).await {
            Ok(f) => f,
            Err(e) => {
                // A corpus with no decisions namespace yet is the common case.
                info!(
                    "[DecisionElevation] no '{}' namespace to re-materialise ({}); read-half skipped",
                    DECISIONS_DIR, e
                );
                return Ok(0);
            }
        };
        if files.is_empty() {
            return Ok(0);
        }

        let mut quads: Vec<Quad> = Vec::new();
        let mut decisions = 0usize;
        for f in &files {
            let content = match self.source.fetch_page(f).await {
                Ok(c) => c,
                Err(e) => {
                    warn!("[DecisionElevation] a decision page could not be fetched");
                    debug!(
                        "[DecisionElevation] fetch decision page '{}' failed: {}",
                        f.path, e
                    );
                    continue;
                }
            };
            let page_quads = decision_page_quads_logged(&content, &f.path);
            if !page_quads.is_empty() {
                decisions += 1;
                quads.extend(page_quads);
            }
        }

        if quads.is_empty() {
            return Ok(0);
        }
        let quad_count = quads.len();
        self.insert_quads_to_store(&quads).await?;
        info!(
            "[DecisionElevation] re-materialised {} decision record(s) ({} quads) into <{}> (ADR-050 read-half)",
            decisions, quad_count, GRAPH_ONTOLOGY
        );
        Ok(decisions)
    }

    /// ADR-2071 — the pure half of post-sync inferred-edge materialisation.
    ///
    /// Delegates every selection rule to [`crate::services::inferred_edge_materialiser`]:
    /// the vacuous-axiom filter (`is_materialisable_subclass_pair`), the reduction of
    /// the reasoner's TRANSITIVE ancestors to IMMEDIATE parents
    /// (`immediate_parents_from_subclass_pairs`), asserted-pair suppression plus the
    /// per-child cap (`select_inferred_edges`), and edge construction with the
    /// `inferred` provenance tag (`build_inferred_edge`). Nothing here re-implements
    /// those rules: the sync is their only caller (the never-called
    /// `OntologyPipelineService` copy was deleted by ADR-2192).
    ///
    /// `resolve` maps a class IRI to a node id (the `IriNodeResolver` in production);
    /// `asserted` is the current graph's node-pair set in BOTH directions.
    /// Deterministic: the same inputs always yield the same edge list.
    pub(crate) fn select_inferred_edges_for_sync(
        axioms: &[OwlAxiom],
        view_axioms: &[OwlAxiom],
        resolve: &dyn Fn(&str) -> Option<u32>,
        asserted: &std::collections::HashSet<(u32, u32)>,
        is_public: &dyn Fn(u32) -> bool,
    ) -> InferredEdgeSelection {
        // Step A: keep the non-vacuous SubClassOf entailments.
        let mut considered_axioms = 0usize;
        let mut subclass_pairs: Vec<(&str, &str)> = Vec::new();
        for axiom in axioms {
            if axiom.axiom_type == AxiomType::SubClassOf
                && mat::is_materialisable_subclass_pair(&axiom.subject, &axiom.object)
            {
                considered_axioms += 1;
                subclass_pairs.push((axiom.subject.as_str(), axiom.object.as_str()));
            }
        }

        // Step B: Whelk emits the TRANSITIVE closure, so reduce to immediate parents
        // — otherwise deep hierarchies materialise long-range grandparent edges.
        let immediate = mat::immediate_parents_from_subclass_pairs(subclass_pairs);

        // Step C: project IRI pairs to node-id pairs, counting unresolved endpoints
        // for the ≥95% coverage gate. `pair_iris` keeps the first IRI pair that
        // produced each node pair so the written edge keeps its provenance metadata.
        let mut unresolved_endpoints = 0usize;
        let mut candidates: Vec<(u32, u32)> = Vec::with_capacity(immediate.len());
        let mut pair_iris: std::collections::HashMap<(u32, u32), (&str, &str)> =
            std::collections::HashMap::new();
        // Between public nodes the closure an anonymous reader's view derives
        // decides: in the whole closure a hidden class between two public ones
        // reduces their link away, and a link that follows only through a hidden
        // class is not in the view's closure at all.
        let public_view =
            mat::immediate_parents_from_subclass_pairs(view_axioms.iter().filter_map(|a| {
                (a.axiom_type == AxiomType::SubClassOf)
                    .then_some((a.subject.as_str(), a.object.as_str()))
            }));
        let both_public = |c: &str, p: &str| matches!((resolve(c), resolve(p)), (Some(c), Some(p)) if is_public(c) && is_public(p));
        let chosen = immediate
            .iter()
            .filter(|(c, p)| !both_public(c, p))
            .chain(public_view.iter().filter(|(c, p)| both_public(c, p)));
        for (child_iri, parent_iri) in chosen {
            let child = resolve(child_iri);
            let parent = resolve(parent_iri);
            if child.is_none() {
                unresolved_endpoints += 1;
            }
            if parent.is_none() {
                unresolved_endpoints += 1;
            }
            if let (Some(c), Some(p)) = (child, parent) {
                candidates.push((c, p));
                pair_iris
                    .entry((c, p))
                    .or_insert((child_iri.as_str(), parent_iri.as_str()));
            }
        }

        // Step D: the shared set-logic — self-loop drop, dedup, asserted-pair
        // suppression (both directions), per-child cap — then tagged construction.
        // Metadata is built only for the SELECTED pairs, not once per axiom.
        let selected = mat::select_inferred_edges(
            &candidates,
            asserted,
            mat::DEFAULT_MAX_INFERRED_PARENTS_PER_CHILD,
            is_public,
        );
        let edges = selected
            .into_iter()
            .map(|(c, p)| {
                let mut edge = mat::build_inferred_edge(c, p)
                    .add_metadata("axiom_type".to_string(), "SubClassOf".to_string());
                if let Some((child_iri, parent_iri)) = pair_iris.get(&(c, p)) {
                    edge = edge
                        .add_metadata("source_iri".to_string(), (*child_iri).to_string())
                        .add_metadata("target_iri".to_string(), (*parent_iri).to_string());
                }
                edge
            })
            .collect();

        InferredEdgeSelection {
            edges,
            considered_axioms,
            immediate_pairs: immediate.len(),
            unresolved_endpoints,
        }
    }

    /// Reason over the ontology store and swap the closure into `shared`, the
    /// one engine the ontology-agent routes read. The startup load and the
    /// post-sync step both come here, so the routes serve exactly the closure
    /// the sync computed.
    ///
    /// The reasoning runs in a fresh engine on the blocking pool; `shared` is
    /// write-locked only for the swap ([`WhelkInferenceEngine::adopt`]), so routes keep answering
    /// from the previous closure while a sync reasons. An empty store is still
    /// reasoned (over the NarrativeGoldmine property hierarchy alone), so the
    /// engine reports a closure that entails nothing rather than none at all.
    pub async fn reason_into_shared(
        onto_repo: &dyn OntologyRepository,
        shared: &RwLock<WhelkInferenceEngine>,
    ) -> Result<SharedReasoning, String> {
        let classes = onto_repo
            .get_classes()
            .await
            .map_err(|e| format!("Failed to load OWL classes: {}", e))?;
        let mut axioms = onto_repo
            .get_axioms()
            .await
            .map_err(|e| format!("Failed to load OWL axioms: {}", e))?;
        axioms.extend(Self::ngm_property_hierarchy_axioms());
        let class_count = classes.len();

        info!(
            "Loading {} classes and {} axioms into Whelk",
            class_count,
            axioms.len()
        );

        // Asserted axioms (disjointWith / equivalentClass / explicit subClassOf)
        // carry the layout forces that inference does not re-derive; keep a copy
        // before `load_ontology` consumes the vec so the post-sync constraint
        // dispatch can map them alongside the inferred closure (ADR-098 D1).
        let asserted_axioms = axioms.clone();

        // Whelk is CPU-bound with no await point, and `main` runs on actix's
        // current-thread runtime: reason on the blocking pool, not the runtime thread.
        let (fresh, results) = tokio::task::spawn_blocking(move || {
            tokio::runtime::Handle::current().block_on(async move {
                let mut fresh = WhelkInferenceEngine::new();
                fresh
                    .load_ontology(classes, axioms)
                    .await
                    .map_err(|e| format!("Whelk load_ontology: {}", e))?;
                let results = fresh
                    .infer()
                    .await
                    .map_err(|e| format!("Whelk infer: {}", e))?;
                Ok::<_, String>((fresh, results))
            })
        })
        .await
        .map_err(|e| format!("Whelk reasoning task: {}", e))??;

        // The previous closure is dropped after the guard is released.
        let previous = shared.write().await.adopt(fresh);
        drop(previous);

        Ok(SharedReasoning {
            class_count,
            asserted_axioms,
            results,
        })
    }

    /// Load the shared engine from the store as it stands, so the routes serve
    /// inference before the first sync completes. Run ahead of the boot sync on
    /// the same task, so it can never overwrite the closure that sync computes.
    pub async fn load_shared_inference(&self) -> Result<usize, String> {
        if !self.sync_switches().await.ontology_reasoning {
            info!(
                "Startup Whelk load skipped: ontology reasoning is off (qualityGates.ontologyReasoning)"
            );
            return Ok(0);
        }
        let started = Instant::now();
        let run = Self::reason_into_shared(self.onto_repo.as_ref(), &self.inference_engine).await?;
        info!(
            "Startup Whelk load: {} classes, {} inferred axioms in {:?}",
            run.class_count,
            run.results.inferred_axioms.len(),
            started.elapsed()
        );
        Ok(run.results.inferred_axioms.len())
    }

    /// Run Whelk EL++ reasoning after all files have been synced.
    /// Loads OWL classes + axioms from Oxigraph, adds the NarrativeGoldmine
    /// property hierarchy, runs inference, stores results, and creates
    /// inferred edges in the knowledge graph.
    ///
    /// With `qualityGates.ontologyReasoning` off (ADR-2192) Whelk does not run:
    /// stored inferred edges are removed and only the asserted axioms are
    /// dispatched as layout constraints.
    async fn run_post_sync_reasoning(
        &self,
        stats: &mut SyncStatistics,
        switches: SyncSwitches,
        listing_complete: bool,
    ) -> Result<usize, String> {
        let reasoning_start = Instant::now();

        if !switches.ontology_reasoning {
            info!("Post-sync reasoning skipped: ontology reasoning is off (qualityGates.ontologyReasoning)");
            self.forget_inference(stats).await;
            self.purge_inferred_edges(stats).await;
            self.dispatch_asserted_constraints_only().await;
            return Ok(0);
        }

        let SharedReasoning {
            class_count,
            asserted_axioms,
            results,
        } = Self::reason_into_shared(self.onto_repo.as_ref(), &self.inference_engine).await?;

        if class_count == 0 {
            info!("No OWL classes in store — skipping inference persistence and edges");
            return Ok(0);
        }

        info!(
            "Whelk produced {} inferred axioms in {}ms",
            results.inferred_axioms.len(),
            results.inference_time_ms
        );

        if let Err(e) = self.onto_repo.store_inference_results(&results).await {
            warn!("Failed to persist inference results: {}", e);
        }

        // PRD-018 WS-2 §B: build the IRI→node index via the LIFTED, reusable
        // `IriNodeResolver` (crate `visionclaw_ontology::services::iri_node_resolver`).
        // The previous inline closure has been promoted to that public struct so
        // the GPU/constraint mapper (ADR-098) can resolve endpoints identically.
        // Behaviour is unchanged: every addressable IRI form is indexed, with a
        // deterministic local-name hash fallback (the same hash that minted
        // every node id), and unresolved endpoints are counted for the
        // ≥95% coverage gate.
        let graph = self.kg_repo.load_graph().await.ok();
        let resolver = match &graph {
            Some(g) => {
                visionclaw_ontology::services::iri_node_resolver::IriNodeResolver::from_nodes(
                    &g.nodes,
                )
            }
            None => visionclaw_ontology::services::iri_node_resolver::IriNodeResolver::new(),
        };

        // ADR-2071: edge selection is the SHARED `inferred_edge_materialiser`
        // set-logic, not a hand-rolled loop. `select_inferred_edges_for_sync` is
        // the pure, unit-testable half (axioms + resolver + asserted set → tagged
        // edges). The asserted pairs come from the snapshot loaded immediately
        // above, so suppression sees the CURRENT edge set — `materialise_domain_roots`
        // and `fold_low_fanout_stubs` have already mutated the graph by this point
        // in `sync_graphs`, which is why this load cannot be folded into an earlier
        // one (see the ADR-2071 verification note).
        // Who is public is the server's one rule, asked for an anonymous reader.
        let public: std::collections::HashSet<u32> = graph
            .iter()
            .flat_map(|g| &g.nodes)
            .filter(|n| node_is_visible(n, None))
            .map(|n| n.id)
            .collect();
        let mut inferred_edge_count = 0;
        let mut selection = InferredEdgeSelection::default();
        if !switches.writes_inferred_edges() {
            info!("Inferred-edge materialisation is off (qualityGates.materialiseInferredEdges): no edge is written");
            self.purge_inferred_edges(stats).await;
        } else if let Some((graph, view)) = self.with_anonymous_closure(graph.as_ref()).await {
            let done = write_inferred_links(
                self.kg_repo.as_ref(),
                graph,
                &results.inferred_axioms,
                &view,
                &|iri| resolver.resolve(iri),
                &|id| public.contains(&id),
                listing_complete,
            )
            .await;
            info!(
                "Inferred edges: {} written, {} outdated removed (ADR-2071, at most {} parents per child, asserted pairs suppressed)",
                done.written,
                done.removed,
                mat::DEFAULT_MAX_INFERRED_PARENTS_PER_CHILD
            );
            inferred_edge_count = done.written;
            stats.total_edges = (stats.total_edges + done.written).saturating_sub(done.removed);
            stats.errors.extend(done.errors);
            selection = done.selection;
        }
        let InferredEdgeSelection {
            considered_axioms,
            immediate_pairs,
            unresolved_endpoints,
            ..
        } = selection;

        // WS-0 release gate: report IRI→node endpoint resolution coverage so
        // the historical "30–50% silent drop" is now observable, not silent.
        // ADR-2071: the denominator is the IMMEDIATE-parent pair set (post
        // transitive reduction), not every considered axiom — those are the pairs
        // materialisation actually has to resolve.
        let total_endpoints = immediate_pairs * 2;
        if total_endpoints > 0 {
            let resolved = total_endpoints.saturating_sub(unresolved_endpoints);
            let coverage = (resolved as f64 / total_endpoints as f64) * 100.0;
            if unresolved_endpoints > 0 {
                warn!(
                    "IRI→node resolution: {}/{} endpoints resolved ({:.1}%); {} unresolved across {} immediate inferred parent pairs from {} SubClassOf axioms (target ≥95%)",
                    resolved,
                    total_endpoints,
                    coverage,
                    unresolved_endpoints,
                    immediate_pairs,
                    considered_axioms
                );
            } else {
                info!(
                    "IRI→node resolution: {}/{} endpoints resolved (100.0%) across {} immediate inferred parent pairs from {} SubClassOf axioms",
                    resolved, total_endpoints, immediate_pairs, considered_axioms
                );
            }
        }

        // PRD-018 WS-3 / ADR-098 D1: push the materialised axioms (asserted +
        // inferred) to the GPU as live-kernel semantic constraints. This is the
        // producer that makes subClassOf attraction / disjointWith separation /
        // sameAs colocation actually move nodes. Skipped (logged) when no
        // GPUManagerActor address is registered (e.g. the sync_github CLI).
        if let Some(graph) = graph {
            self.dispatch_semantic_constraints(
                asserted_axioms,
                results.inferred_axioms,
                (*graph).clone(),
            )
            .await;
        } else {
            warn!("Post-sync reasoning: graph unavailable, skipping semantic constraint dispatch");
        }

        info!(
            "Post-sync reasoning complete in {:?}: {} inferred edges",
            reasoning_start.elapsed(),
            inferred_edge_count
        );
        Ok(inferred_edge_count)
    }

    /// `graph` with the closure an anonymous reader's view of it derives, by the
    /// server's one rule of what that reader may see. `None` writes and removes
    /// no inferred link: no graph, no page in it, or the view cannot be reasoned.
    async fn with_anonymous_closure<'a>(
        &self,
        graph: Option<&'a Arc<visionclaw_domain::models::graph::GraphData>>,
    ) -> Option<(
        &'a visionclaw_domain::models::graph::GraphData,
        Vec<OwlAxiom>,
    )> {
        let graph = graph.filter(|g| !g.nodes.is_empty())?;
        match anonymous_closure(self.onto_repo.as_ref(), graph).await {
            Ok(view) => Some((graph.as_ref(), view)),
            Err(e) => {
                warn!("Inferred edges left as they are: {e}");
                None
            }
        }
    }

    /// With reasoning off (ADR-2192), drop every earlier inference so nothing serves it: the
    /// shared Whelk closure (the ontology-agent routes and the full-access hierarchy read it)
    /// and the stored inferred graph, which holds the persisted inference results and their
    /// run id (`/api/ontology/inference/results`, `/inferred`). With no closure and no stored
    /// run the gated per-view reads have nothing to intersect and do not reason. Non-fatal.
    async fn forget_inference(&self, stats: &mut SyncStatistics) {
        if let Err(e) = self.inference_engine.write().await.clear().await {
            warn!(
                "Reasoning off: clearing the shared Whelk closure failed: {}",
                e
            );
            stats.errors.push(format!("inference_clear: {}", e));
        }
        if let Err(e) = self.onto_repo.clear_inferred_graph().await {
            warn!(
                "Reasoning off: clearing the stored inferred graph failed: {}",
                e
            );
            stats.errors.push(format!("inferred_graph_clear: {}", e));
        }
    }

    /// Remove the stored `inferred:true` edges (ADR-2192): run when a sync is
    /// not writing inferred edges, so switching them off also clears the ones
    /// an earlier sync wrote. Non-fatal.
    async fn purge_inferred_edges(&self, stats: &mut SyncStatistics) {
        let graph = match self.kg_repo.load_graph().await {
            Ok(g) => g,
            Err(e) => {
                warn!("Inferred-edge purge: load_graph failed (non-fatal): {}", e);
                return;
            }
        };
        let ids = stored_inferred_edge_ids(&graph);
        if ids.is_empty() {
            return;
        }
        let n = ids.len();
        match self.kg_repo.batch_remove_edges(ids).await {
            Ok(()) => {
                info!("Removed {} stored inferred edges", n);
                stats.total_edges = stats.total_edges.saturating_sub(n);
            }
            Err(e) => {
                warn!("Inferred-edge purge failed (non-fatal): {}", e);
                stats.errors.push(format!("inferred_edge_purge: {}", e));
            }
        }
    }

    /// With reasoning off, the asserted axioms (subClassOf, disjointWith,
    /// equivalentClass as written) still map to layout constraints; only the
    /// inferred closure is missing (ADR-2192).
    async fn dispatch_asserted_constraints_only(&self) {
        let mut asserted = match self.onto_repo.get_axioms().await {
            Ok(a) => a,
            Err(e) => {
                warn!(
                    "Asserted-only constraint dispatch: get_axioms failed: {}",
                    e
                );
                return;
            }
        };
        asserted.extend(Self::ngm_property_hierarchy_axioms());
        match self.kg_repo.load_graph().await {
            Ok(graph) => {
                self.dispatch_semantic_constraints(asserted, Vec::new(), (*graph).clone())
                    .await
            }
            Err(e) => warn!(
                "Asserted-only constraint dispatch: load_graph failed: {}",
                e
            ),
        }
    }

    /// PRD-018 WS-3 / ADR-098 D1 — map OWL axioms (asserted, never the Whelk
    /// subClassOf/partOf closure, ADR-2204 D5) to live-kernel constraints and upload them to the GPU.
    ///
    /// Sends `ApplyMaterializedAxioms` to the GPUManagerActor, which routes to
    /// the OntologyConstraintActor where the canonical `map_axioms_to_constraints`
    /// anti-corruption mapper runs. No-op (logged) when the GPU address is unset.
    async fn dispatch_semantic_constraints(
        &self,
        asserted_axioms: Vec<OwlAxiom>,
        inferred_axioms: Vec<OwlAxiom>,
        graph: visionclaw_domain::models::graph::GraphData,
    ) {
        let Some((gpu_addr, numbers)) = self.gpu_manager_addr.get() else {
            info!(
                "Post-sync reasoning: GPUManagerActor address not registered — {} asserted + {} inferred axioms NOT pushed as constraints (CLI/headless run)",
                asserted_axioms.len(),
                inferred_axioms.len()
            );
            return;
        };

        let materialized = crate::physics::ontology_constraint_mapper::constraint_axioms(
            asserted_axioms,
            inferred_axioms,
        );
        let axiom_count = materialized.len();

        info!(
            "Post-sync reasoning: dispatching {} materialised axioms over {} nodes to the GPU constraint mapper",
            axiom_count,
            graph.nodes.len()
        );

        let msg = crate::actors::messages::ApplyMaterializedAxioms {
            axioms: materialized,
            graph_data: graph,
            numbers: numbers.current(),
        };

        match gpu_addr.send(msg).await {
            Ok(Ok(produced)) => info!(
                "Post-sync reasoning: {} live-kernel semantic constraints produced from {} axioms",
                produced, axiom_count
            ),
            Ok(Err(e)) => warn!("Post-sync reasoning: constraint mapping failed: {}", e),
            Err(e) => warn!("Post-sync reasoning: GPUManagerActor mailbox error: {}", e),
        }
    }

    /// NarrativeGoldmine property hierarchy axioms for Whelk reasoning.
    /// Declares: requires subPropertyOf dependsOn,
    /// uses/supports/implements subPropertyOf utilises,
    /// hasPart/isPartOf transitive, relatesTo/similarTo symmetric,
    /// hasPart inverseOf isPartOf, enables inverseOf enabledBy.
    pub(crate) fn ngm_property_hierarchy_axioms() -> Vec<OwlAxiom> {
        let sub_prop = |sub: &str, sup: &str| OwlAxiom {
            id: None,
            axiom_type: AxiomType::SubPropertyOf,
            subject: format!("https://narrativegoldmine.com/ns/v1#{sub}"),
            object: format!("https://narrativegoldmine.com/ns/v1#{sup}"),
            annotations: std::collections::HashMap::new(),
        };
        let transitive = |prop: &str| OwlAxiom {
            id: None,
            axiom_type: AxiomType::TransitiveProperty,
            subject: format!("https://narrativegoldmine.com/ns/v1#{prop}"),
            object: String::new(),
            annotations: std::collections::HashMap::new(),
        };
        let symmetric = |prop: &str| OwlAxiom {
            id: None,
            axiom_type: AxiomType::SymmetricProperty,
            subject: format!("https://narrativegoldmine.com/ns/v1#{prop}"),
            object: String::new(),
            annotations: std::collections::HashMap::new(),
        };
        let inverse = |p1: &str, p2: &str| OwlAxiom {
            id: None,
            axiom_type: AxiomType::InverseProperties,
            subject: format!("https://narrativegoldmine.com/ns/v1#{p1}"),
            object: format!("https://narrativegoldmine.com/ns/v1#{p2}"),
            annotations: std::collections::HashMap::new(),
        };

        vec![
            // Property hierarchy: requires subPropertyOf dependsOn
            sub_prop("requires", "dependsOn"),
            // uses, supports, implements subPropertyOf utilises
            sub_prop("uses", "utilises"),
            sub_prop("supports", "utilises"),
            sub_prop("implements", "utilises"),
            // Transitive properties
            transitive("hasPart"),
            transitive("isPartOf"),
            transitive("dependsOn"),
            // Symmetric properties
            symmetric("relatesTo"),
            symmetric("similarTo"),
            // Inverse property pairs
            inverse("hasPart", "isPartOf"),
            inverse("enables", "enabledBy"),
            inverse("implements", "implementedBy"),
        ]
    }

    /// Whether the gate lets the page at `path` into the graph; `None` if it cannot be read.
    async fn is_admitted(&self, path: &str, files: &[CorpusPage], gate: Gate<'_>) -> Option<bool> {
        let listed = files.iter().find(|f| f.path == path).cloned();
        let page = listed.or_else(|| self.source.page_at(path))?;
        match self.source.fetch_page(&page).await {
            Ok(content) => Some(gate.admits(&content, path)),
            Err(e) => {
                warn!("A knowledge page could not be fetched");
                debug!("Error fetching {}: {}", path, e);
                None
            }
        }
    }

    /// What the file at `path` is as a claimant of a node, and the names it has in the record of
    /// unpublished pages, if it could be fetched.
    async fn standing(
        &self,
        path: &str,
        files: &[CorpusPage],
        gate: Gate<'_>,
    ) -> (Standing, Option<Option<WithheldPage>>) {
        let listed = files.iter().find(|f| f.path == path).cloned();
        let Some(page) = listed.or_else(|| self.source.page_at(path)) else {
            return (Standing::Unreadable, None);
        };
        match self.source.fetch_page(&page).await {
            Ok(content) => {
                let rules = visionclaw_domain::vault::Rules::for_path(path, gate.vocabulary);
                let admitted = gate.admits(&content, path);
                let names = withheld_pages::judge(path, &content, rules, gate.base_paths, admitted);
                let standing = gate.standing(&content, path);
                (standing, Some(standing.of_names(names)))
            }
            Err(e) => {
                warn!("A file that shares its node could not be fetched");
                debug!("A file that shares its node could not be fetched: {}", e);
                (Standing::Unreadable, None)
            }
        }
    }

    /// Settle which file has each shared node, and tell the operator. Returns the paths of the
    /// files that give way, and what was found out about those that could be read: a private one
    /// stays on the record of unpublished pages.
    async fn settle_shared_nodes(
        &self,
        shared: &[SharedNode],
        files: &[CorpusPage],
        listing_complete: bool,
        gate: Gate<'_>,
        stats: &mut SyncStatistics,
    ) -> (std::collections::HashSet<String>, withheld_pages::Judged) {
        let mut give_way = std::collections::HashSet::new();
        let mut judged = withheld_pages::Judged::new();
        let mut told = Vec::new();
        for node in shared.iter().filter(|node| !node.is_page_and_twin()) {
            let mut standing = std::collections::HashMap::new();
            for claim in node.claims() {
                let (is, names) = self.standing(&claim.path, files, gate).await;
                standing.insert(claim.path.as_str(), is);
                judged.extend(names.map(|names| (claim.path.clone(), names)));
            }
            give_way.extend(node.giving_way(&standing, listing_complete));
            let paths = node.claims().map(|claim| claim.path.clone());
            told.push(paths.collect::<Vec<_>>());
            let public = node.claims().map(|claim| claim.path.clone());
            let public: Vec<String> = public
                .filter(|path| standing[path.as_str()] == Standing::Public)
                .collect();
            if public.len() > 1 {
                stats.pages_sharing_a_node.push(public);
            }
        }
        if !told.is_empty() {
            warn!(
                "{} node(s) have several files each, of which one can be in the graph; {} file(s) \
                 are left out. The answer of the sync names the public ones to rename",
                told.len(),
                give_way.len()
            );
            // Private files are among them.
            debug!("Files with one node: {told:?}");
        }
        judged.retain(|path, _| give_way.contains(path));
        (give_way, judged)
    }

    /// Process a batch of files incrementally — adds nodes/edges to an
    /// already-cleared store without wiping previous batches. Bridge edges
    /// (cross-graph, e.g. agent↔knowledge) are collected into `deferred_edges`
    /// for a final pass after all nodes from every batch are present.
    async fn process_batch_incremental(
        &self,
        files: &[CorpusPage],
        stats: &mut SyncStatistics,
        deferred_edges: &mut Vec<Edge>,
        scope: SyncScope<'_>,
    ) -> Result<PageVerdicts, String> {
        let mut verdicts = PageVerdicts::new();
        let mut published = Vec::new();
        let mut approvals = stats.approvals;
        let mut failed = 0;
        let mut batch_nodes = std::collections::HashMap::new();
        let mut batch_edges = std::collections::HashMap::new();
        let mut public_pages = std::collections::HashSet::new();
        // IDs in `batch_nodes` that are wikilink/IRI stubs rather than authored
        // nodes. Stubs persist via the insert-if-absent path so they can never
        // overwrite a real node already in the store (from an earlier batch or
        // a previous incremental sync).
        let mut batch_stub_ids: std::collections::HashSet<u32> = std::collections::HashSet::new();

        const PARALLEL_FETCHES: usize = 8;

        fn create_fetch_future(
            source: Arc<dyn CorpusSource>,
            file: CorpusPage,
        ) -> futures::future::BoxFuture<'static, (CorpusPage, Result<String, String>)> {
            Box::pin(async move {
                let result = source.fetch_page(&file).await;
                (file, result)
            })
        }

        let mut fetch_futures: FuturesUnordered<_> = FuturesUnordered::new();
        let mut fetched_contents: Vec<(CorpusPage, Result<String, String>)> =
            Vec::with_capacity(files.len());
        let mut file_iter = files.iter().cloned().peekable();

        while fetch_futures.len() < PARALLEL_FETCHES {
            if let Some(file) = file_iter.next() {
                fetch_futures.push(create_fetch_future(Arc::clone(&self.source), file));
            } else {
                break;
            }
        }

        while let Some((file, content_result)) = fetch_futures.next().await {
            fetched_contents.push((file, content_result));
            if let Some(file) = file_iter.next() {
                fetch_futures.push(create_fetch_future(Arc::clone(&self.source), file));
            }
        }

        for (idx, (file, content_result)) in fetched_contents.into_iter().enumerate() {
            if idx % 10 == 0 && idx > 0 {
                info!(
                    "  Progress: {}/{} files (nodes: {}, edges: {})",
                    idx,
                    files.len(),
                    batch_nodes.len(),
                    batch_edges.len()
                );
            }

            match content_result {
                Ok(content) => {
                    let gate = Gate {
                        base_paths: scope.vault.base_paths(),
                        vocabulary: scope.vocabulary,
                    };
                    let admitted = gate.admits(&content, &file.path);
                    let approval = scope
                        .roster
                        .filter(|_| admitted)
                        .map(|roster| approval_state(&content, roster));
                    match self
                        .process_fetched_file(
                            &file,
                            &content,
                            approval,
                            &mut batch_nodes,
                            &mut batch_edges,
                            &mut public_pages,
                            &mut batch_stub_ids,
                            scope,
                        )
                        .await
                    {
                        Ok(()) => {
                            stats.kg_files_processed += 1;
                            if admitted {
                                published.push(file.name.clone());
                            }
                            if let (Some(counts), Some(state)) = (approvals.as_mut(), approval) {
                                if page_is_public(&content, scope.rules_for(&file.path)) {
                                    counts.add(state);
                                }
                            }
                            verdicts.insert(file.path.clone(), admitted);
                            let names = withheld_pages::judge(
                                &file.path,
                                &content,
                                scope.rules_for(&file.path),
                                scope.vault.base_paths(),
                                admitted,
                            );
                            let names = gate.standing(&content, &file.path).of_names(names);
                            let mut judged = scope.judged.lock().unwrap_or_else(|e| e.into_inner());
                            judged.insert(file.path.clone(), names);
                            drop(judged);
                            if admitted {
                                self.keep_for_mirror(&file.path, content, scope);
                            }
                        }
                        Err(e) => {
                            debug!("Error processing {}: {}", file.path, e);
                            failed += 1;
                            stats.errors.push(format!("{}: {}", file.name, e));
                        }
                    }
                }
                Err(e) => {
                    debug!("Error fetching {}: {}", file.path, e);
                    failed += 1;
                    stats.errors.push(format!("{}: {}", file.name, e));
                }
            }
        }

        if failed > 0 {
            // It may be a private one: its name is for the caller of the sync, not for the log.
            warn!("{} page(s) of this batch could not be read or used", failed);
        }

        if !batch_nodes.is_empty() {
            let node_vec: Vec<_> = batch_nodes.into_values().collect();
            let all_edges: Vec<_> = batch_edges.into_values().collect();

            info!(
                "Adding batch: {} nodes ({} stubs), {} edges",
                node_vec.len(),
                batch_stub_ids.len(),
                all_edges.len()
            );

            // Collect node IDs in this batch for bridge-edge detection.
            let batch_node_ids: std::collections::HashSet<u32> =
                node_vec.iter().map(|n| n.id).collect();

            // Authored nodes UPSERT (replace prior triples); stubs insert only
            // if the id is absent from the store, so a wikilink stub can never
            // wipe or pollute a real node written by an earlier batch or a
            // previous incremental sync.
            let (real_nodes, stub_nodes): (Vec<_>, Vec<_>) = node_vec
                .into_iter()
                .partition(|n| !batch_stub_ids.contains(&n.id));

            // First, so that a class never stands beside a node of another page: the routes would
            // show it as that page's.
            for node in &real_nodes {
                if let Some(iri) = scope.class_left_behind(node) {
                    self.onto_repo
                        .withdraw_corpus_class(iri)
                        .await
                        .map_err(|e| format!("withdraw_corpus_class: {}", e))?;
                }
            }

            match self.kg_repo.batch_add_nodes(real_nodes).await {
                Ok(ids) => {
                    stats.total_nodes += ids.len();
                    info!("  Wrote {} authored nodes", ids.len());
                }
                Err(e) => {
                    error!("batch_add_nodes failed: {}", e);
                    return Err(format!("batch_add_nodes: {}", e));
                }
            }

            match self.kg_repo.batch_add_nodes_if_absent(stub_nodes).await {
                Ok(ids) => {
                    stats.total_nodes += ids.len();
                    info!("  Wrote {} stub nodes (if-absent)", ids.len());
                }
                Err(e) => {
                    error!("batch_add_nodes_if_absent failed: {}", e);
                    return Err(format!("batch_add_nodes_if_absent: {}", e));
                }
            }

            // Partition edges: same-batch edges (both endpoints in this batch)
            // are written immediately; cross-batch edges are deferred.
            let mut immediate_edges = Vec::new();
            for edge in all_edges {
                if batch_node_ids.contains(&edge.source) && batch_node_ids.contains(&edge.target) {
                    immediate_edges.push(edge);
                } else {
                    deferred_edges.push(edge);
                }
            }

            if !immediate_edges.is_empty() {
                match self.kg_repo.batch_add_edges(immediate_edges.clone()).await {
                    Ok(ids) => {
                        stats.total_edges += ids.len();
                        info!(
                            "  Wrote {} same-batch edges ({} deferred)",
                            ids.len(),
                            deferred_edges.len()
                        );
                    }
                    Err(e) => {
                        warn!("batch_add_edges (same-batch) failed: {} — deferring all", e);
                        deferred_edges.extend(immediate_edges);
                    }
                }
            }
        } else {
            warn!("Batch is empty after processing — nothing to save");
        }

        // Named only now that the batch is in the store.
        stats.processed_pages.append(&mut published);
        stats.approvals = approvals;
        Ok(verdicts)
    }

    /// Take out of the stores every page an earlier sync put there that the
    /// gate refused in this one (`verdicts`), or that left the corpus
    /// (`vanished`), also after the record of it was lost (`forgotten`, by node). Returns the number
    /// of nodes removed.
    ///
    /// A `knowledge/` and a `working/` page of one name share a node. When the
    /// other page is public it takes the node over, with its own content;
    /// otherwise the node goes, with its edges and its ontology class. The
    /// class goes first: the ontology routes hide a class because its node is
    /// hidden, so a class left behind by its node would be shown to everyone.
    ///
    /// The other page may be one that an incomplete listing left out (`unlisted`). It is then read
    /// by its path. If that fails the node goes all the same, because it may show the refused page,
    /// and the path joins `read_again` so that the page returns when it is listed again.
    // One argument more than clippy likes: the sync's own state, as in `process_fetched_file`.
    #[allow(clippy::too_many_arguments)]
    async fn withdraw_held_back(
        &self,
        files: &[CorpusPage],
        unlisted: &[String],
        read_again: &mut Vec<String>,
        (vanished, forgotten): (&[String], &[u32]),
        verdicts: &PageVerdicts,
        stats: &mut SyncStatistics,
        deferred_edges: &mut Vec<Edge>,
        scope: SyncScope<'_>,
    ) -> Result<usize, String> {
        use std::collections::HashSet;
        let node_id = |path: &str| {
            let identity = scope.vault.identity_of(path)?;
            Some(self.kg_parser.page_name_to_id(&identity))
        };
        let refused: HashSet<u32> = verdicts
            .iter()
            .filter(|(_, admitted)| !**admitted)
            .map(|(path, _)| path)
            .chain(vanished)
            .filter_map(|path| node_id(path))
            .chain(forgotten.iter().copied())
            .collect();
        if refused.is_empty() {
            return Ok(0);
        }
        let graph = self
            .kg_repo
            .load_graph()
            .await
            .map_err(|e| format!("load_graph: {}", e))?;
        let mut remove: HashSet<u32> = graph
            .nodes
            .iter()
            .map(|n| n.id)
            .filter(|id| refused.contains(id))
            .collect();
        if remove.is_empty() {
            return Ok(0);
        }

        let mut left_out = Vec::new();
        for path in unlisted {
            if !node_id(path).is_some_and(|id| remove.contains(&id)) {
                continue;
            }
            match self.source.page_at(path) {
                Some(page) => left_out.push(page),
                None => read_again.push(path.clone()),
            }
        }
        // The surviving twins, a knowledge page before a working one.
        let mut twins: Vec<(u32, &CorpusPage)> = files
            .iter()
            .chain(&left_out)
            .filter(|f| verdicts.get(&f.path) != Some(&false))
            .filter_map(|f| Some((node_id(&f.path)?, f)))
            .filter(|(id, _)| remove.contains(id))
            .collect();
        twins.sort_by_key(|(_, f)| !is_knowledge_path(&f.path));
        // No knowledge page holds these ids any more unless it is itself among
        // the twins, so a working twin writes over the stored node.
        let knowledge_ids: HashSet<u32> =
            scope.knowledge_ids.difference(&remove).copied().collect();
        let twin_scope = SyncScope {
            knowledge_ids: &knowledge_ids,
            ..scope
        };
        for (id, twin) in twins {
            if !remove.contains(&id) {
                continue;
            }
            // A knowledge page stored in this sync already holds the node.
            if is_knowledge_path(&twin.path) && verdicts.contains_key(&twin.path) {
                remove.remove(&id);
                continue;
            }
            let counted = stats.approvals;
            let stored = self
                .process_batch_incremental(
                    std::slice::from_ref(twin),
                    stats,
                    deferred_edges,
                    twin_scope,
                )
                .await?;
            // Read a second time in this sync: already counted.
            if verdicts.contains_key(&twin.path) {
                stats.approvals = counted;
            }
            match stored.get(&twin.path) {
                Some(true) => {
                    remove.remove(&id);
                }
                Some(false) => {}
                None if unlisted.contains(&twin.path) => read_again.push(twin.path.clone()),
                // Not read: fail, so that nothing is recorded and the next
                // sync settles this node.
                None => return Err(format!("{} could not be read", twin.path)),
            }
        }

        // A twin read twice in this sync must not count its links twice.
        let mut seen = HashSet::new();
        deferred_edges.retain(|e| seen.insert(e.id.clone()));

        // Also a class that another page gives as well: the store may have the words of this one.
        // Later in this sync it comes back with those of the other.
        for node in graph.nodes.iter().filter(|n| remove.contains(&n.id)) {
            if let Some(iri) = node.owl_class_iri.as_deref() {
                self.onto_repo
                    .withdraw_corpus_class(iri)
                    .await
                    .map_err(|e| format!("withdraw_corpus_class: {}", e))?;
            }
        }
        let edges: Vec<String> = graph
            .edges
            .iter()
            .filter(|e| remove.contains(&e.source) || remove.contains(&e.target))
            .map(|e| e.id.clone())
            .collect();
        if !edges.is_empty() {
            self.kg_repo
                .batch_remove_edges(edges)
                .await
                .map_err(|e| format!("batch_remove_edges: {}", e))?;
        }
        self.kg_repo
            .batch_remove_nodes(remove.iter().copied().collect())
            .await
            .map_err(|e| format!("batch_remove_nodes: {}", e))?;
        Ok(remove.len())
    }

    /// Process one pre-fetched file, populating nodes/edges in-place.
    ///
    /// The page is parsed once, by [`parse_page`] (`vault_core`). A page that
    /// declares ontology content — `type: Class|Property|Individual` under
    /// `knowledge/` — becomes a canonical ontology node here; every other page
    /// takes the plain markdown/wikilink path. Both paths apply the same §V4
    /// gate. Identity is the page's §V1 vault identity on both paths, so a
    /// class and every link into it agree on one node id.
    // The four `&mut` accumulators are one logical value (the batch being
    // built) and would read better bundled; that refactor touches every call
    // site in this file and is deliberately left for its own change.
    #[allow(clippy::too_many_arguments)]
    async fn process_fetched_file(
        &self,
        file: &CorpusPage,
        content: &str,
        approval: Option<ApprovalState>,
        nodes: &mut std::collections::HashMap<u32, visionclaw_domain::models::node::Node>,
        edges: &mut std::collections::HashMap<String, Edge>,
        public_pages: &mut std::collections::HashSet<String>,
        stub_ids: &mut std::collections::HashSet<u32>,
        scope: SyncScope<'_>,
    ) -> Result<(), String> {
        debug!("Processing file: {} ({} bytes)", file.name, content.len());

        let parsed = match parse_page(content, &file.path, scope.vault.base_paths()) {
            Ok(Some(parsed)) => parsed,
            Ok(None) => {
                self.process_plain_vault_file(
                    file, content, approval, nodes, edges, stub_ids, scope,
                );
                // VC-21-S1-01: an opt-in draft suggestion for a page the §V4
                // gate admitted and that declares no `type`. After the node is
                // built and independent of it: the result is never read back.
                if let Some(jev) = scope.jev {
                    if page_is_kg_included(content, scope.rules_for(&file.path)) {
                        if let Some(facts) = crate::services::jev_ingest::page_facts(
                            content,
                            &file.path,
                            scope.vocabulary,
                        ) {
                            let _ = jev.suggest(&facts).await;
                        }
                    }
                }
                return Ok(());
            }
            Err(e) => {
                // Unreadable frontmatter means an unreadable publication flag:
                // fail closed.
                warn!("Skipping a page whose frontmatter cannot be read");
                debug!("Skipping {}: {}", file.path, e);
                return Ok(());
            }
        };

        // §V4: the one publication gate, shared with the plain path. A class
        // page is published iff its frontmatter says `public: true`, which is
        // the boundary `vault build` projects the ontology through too.
        if !page_is_kg_included(content, scope.rules_for(&file.path)) {
            debug!(
                "Skipped non-public {} page: {}",
                parsed.ontology_type, file.name
            );
            return Ok(());
        }

        // The listing was filtered on this rule, so `None` here is a defect in
        // the caller, not a page to invent an identity for.
        let Some(identity) = scope.vault.identity_of(&file.path) else {
            warn!("Skipping a file that is not a page under the base paths");
            debug!("Skipping {}: not a page under the base paths", file.path);
            return Ok(());
        };
        let source_id = self.kg_parser.page_name_to_id(&identity);
        let entity = &parsed.entity;
        let mut page_node =
            build_node_from_entity(entity, &identity, source_id, self.kg_parser.as_ref());
        enrich_node_from_frontmatter(&mut page_node, &parsed, &identity, content);
        if let Some(h) = scope.history.get(&file.path) {
            h.temporal_keys().write(&mut page_node.metadata);
        }
        scope.sign(&mut page_node, &file.path);
        settle_domain(&mut page_node, &file.path);
        // Total outbound wikilink degree (resolved + dangling). Dangling links
        // do not materialise stub nodes, so this count is the weight signal
        // the GPU can consume for connectivity-based mass.
        page_node.metadata.insert(
            "wikilink_count".to_string(),
            entity.outbound_links.len().to_string(),
        );
        // Q16: the ontology bundle is built from this stamp, never from a
        // node's IRI shape or its directory alone.
        page_node
            .metadata
            .insert(ONTOLOGY_TYPE_KEY.to_string(), parsed.ontology_type.clone());
        write_approval_state(&mut page_node, approval);
        nodes.insert(source_id, page_node);
        // A real authored node always supersedes a stub — or a yielding
        // working-graph twin — that a sibling file put in this batch earlier.
        stub_ids.remove(&source_id);
        if entity.public {
            public_pages.insert(entity.slug.clone());
        }

        // Outbound wikilinks — the curated `links` list, else the body scan.
        // No stub is materialised for a missing target: dangling edges are
        // pruned at the deferred pass and feed `wikilink_count` instead.
        for link in &entity.outbound_links {
            let resolved = scope.vault.resolve(&link.target_slug, &identity);
            let target_id = self.kg_parser.page_name_to_id(resolved.target());
            if target_id == source_id {
                continue;
            }
            let edge_id = format!("{}_{}_wikilink", source_id, target_id);
            edges.entry(edge_id.clone()).or_insert_with(|| Edge {
                id: edge_id,
                source: source_id,
                target: target_id,
                weight: RelationSchema::builtin().producer_weight(Producer::Wikilink),
                edge_type: Some("explicit_link".to_string()),
                metadata: None,
                owl_property_iri: None,
                provenance: Some(visionclaw_domain::models::edge::EdgeProvenance::Asserted),
            });
        }

        // Elevation provenance: `elevatedFrom: "[[X]]"` becomes a typed bridge
        // edge from the class node to its working-graph origin page. Targets
        // that are not authored nodes fold to weight at the deferred pass like
        // any dangling link.
        // Only `elevatedFrom` is read here, not publication; the page has passed the gate.
        if let Some(name) =
            visionclaw_domain::vault::parse(content, scope.rules_for(&file.path)).elevated_from
        {
            let resolved = scope.vault.resolve(&name, &identity);
            let target_id = self.kg_parser.page_name_to_id(resolved.target());
            if target_id != source_id {
                let edge_id = format!("{}_{}_elevated_from", source_id, target_id);
                edges.entry(edge_id.clone()).or_insert_with(|| Edge {
                    id: edge_id,
                    source: source_id,
                    target: target_id,
                    weight: RelationSchema::builtin().producer_weight(Producer::ElevatedFrom),
                    edge_type: Some("elevated_from".to_string()),
                    metadata: None,
                    owl_property_iri: None,
                    provenance: Some(visionclaw_domain::models::edge::EdgeProvenance::Asserted),
                });
            }
        }

        // Typed semantic edges from the frontmatter relations the vocabulary
        // declares (`is-a` -> rdfs:subClassOf, `requires` -> vc:requires, …).
        // Each overwrites the generic wikilink edge for the same pair, so the
        // semantic type wins; the predicate IRI rides on the edge so the
        // assert-graph rebuild writes the real axiom. Like wikilinks, typed
        // edges join AUTHORED nodes only: a long-tail target with no page
        // mints no node (`vault build` models those as `skos:Concept` tail
        // stubs, not classes) and its edge is pruned at the deferred pass.
        if let Some(vocab) = scope.vocabulary {
            for edge in self.relation_edges(&parsed, vocab, &identity, source_id, scope) {
                edges.remove(&format!("{}_{}_wikilink", source_id, edge.target));
                edges.insert(edge.id.clone(), edge);
            }
        }

        Ok(())
    }

    /// One typed edge per frontmatter relation target, for every relation key
    /// the vocabulary declares. A relation whose predicate the schema ignores
    /// (`rdf:type`) is skipped; one it does not know is quarantined with a
    /// counted warning. Either way its targets are still in the page's
    /// `links` list, so connectivity is not lost.
    fn relation_edges(
        &self,
        parsed: &ParsedPage,
        vocab: &Vocabulary,
        identity: &str,
        source_id: u32,
        scope: SyncScope<'_>,
    ) -> Vec<Edge> {
        let mut out = Vec::new();
        let mut ignored = 0usize;
        let schema = RelationSchema::builtin();
        for (key, def) in &vocab.relations {
            let targets = parsed.page.frontmatter.wikilinks(key);
            if targets.is_empty() {
                continue;
            }
            let predicate = vocab.expand(&def.owl);
            let relation = match schema.classify(&predicate) {
                PredicateClass::Relation(relation) => relation,
                PredicateClass::Ignored => {
                    ignored += targets.len();
                    continue;
                }
                PredicateClass::Unknown => {
                    // Quarantine: no edge, no invented defaults (ADR-2204 D1).
                    // Counted per predicate; the raw IRI is kept in the ledger.
                    if Quarantine::global().record(&predicate, targets.len() as u64) {
                        warn!(
                            "A relation expands to predicate {predicate} which is not in \
                             crates/visionclaw-domain/data/relations.yaml; quarantined (no edge, not drawn, no physics)"
                        );
                        debug!(
                            "{}: relation `{key}` is quarantined",
                            parsed.entity.source_path
                        );
                    }
                    continue;
                }
            };
            let edge_type = relation.label.as_str();
            let weight = relation
                .legacy_weight
                .unwrap_or_else(|| unreachable!("loader requires a weight on every producer"));
            for link in targets {
                let resolved = scope.vault.resolve(&link.target, identity);
                let target_id = self.kg_parser.page_name_to_id(resolved.target());
                if target_id == source_id {
                    continue;
                }
                let mut metadata = std::collections::HashMap::new();
                metadata.insert("relation".to_string(), key.clone());
                out.push(Edge {
                    id: format!("{}_{}_{}", source_id, target_id, key),
                    source: source_id,
                    target: target_id,
                    weight,
                    edge_type: Some(edge_type.to_string()),
                    owl_property_iri: Some(predicate.clone()),
                    metadata: Some(metadata),
                    provenance: Some(visionclaw_domain::models::edge::EdgeProvenance::Asserted),
                });
            }
        }
        if ignored > 0 {
            debug!(
                "{}: {} relation target(s) under predicates the schema ignores",
                parsed.entity.source_path, ignored
            );
        }
        out
    }

    /// Ingest for every page that declares no ontology content — the working
    /// knowledge graph and any untyped knowledge page. The markdown parser
    /// emits a `page` node plus an edge for every `[[wikilink]]`; targets that
    /// another file materialises as a real node connect, the rest dangle
    /// harmlessly until their page syncs.
    ///
    /// Identity is the page's §V1 vault identity, hashed exactly as the
    /// ontology path hashes it, so a working-graph page and a knowledge page
    /// sharing an identity resolve to one node — the intended cross-graph
    /// join. The knowledge page wins that join: a working twin is written as
    /// a yielding (insert-if-absent) node, so it never clobbers the class
    /// whichever batch either lands in.
    #[allow(clippy::too_many_arguments)]
    fn process_plain_vault_file(
        &self,
        file: &CorpusPage,
        content: &str,
        approval: Option<ApprovalState>,
        nodes: &mut std::collections::HashMap<u32, visionclaw_domain::models::node::Node>,
        edges: &mut std::collections::HashMap<String, Edge>,
        stub_ids: &mut std::collections::HashSet<u32>,
        scope: SyncScope<'_>,
    ) {
        // §V4 gate: frontmatter `public: true` (or a valid `owl-class`).
        if !page_is_kg_included(content, scope.rules_for(&file.path)) {
            debug!(
                "Skipped non-public page: {} (no frontmatter `public: true`/`owl-class`)",
                file.name
            );
            return;
        }

        // §V1 identity: the vault-relative path, NOT `file.name`. A basename
        // collapses every namespaced page onto its leaf, which merged distinct
        // pages (`ETSI_Domain_Infrastructure/Security` with the root
        // `Security`) and orphaned every bare link into a subfolder.
        let Some(identity) = scope.vault.identity_of(&file.path) else {
            warn!("Skipping a file that is not a page under the base paths");
            debug!("Skipping {}: not a page under the base paths", file.path);
            return;
        };
        let vault_path = format!("{identity}.md");
        let parsed = self.kg_parser.parse_with_index(
            content,
            &vault_path,
            Some(scope.vault.index()),
            scope.rules_for(&file.path),
        );

        // Parser output mixes the authored page node with `linked_page` stubs
        // for its wikilink targets. Stubs are DROPPED entirely: wikilinks
        // contribute edges between authored nodes only (dangling edges are
        // pruned at the deferred pass), plus a wikilink_count weight signal on
        // the page node. Materialising stubs put 11k+ phantom nodes in the
        // Knowledge population.
        let wikilink_count = parsed.edges.len();
        for mut node in parsed.nodes {
            let is_stub = node
                .metadata
                .get("type")
                .map(|t| t == "linked_page")
                .unwrap_or(false);
            if is_stub {
                continue;
            }
            settle_domain(&mut node, &file.path);
            scope.sign(&mut node, &file.path);
            node.metadata
                .insert("wikilink_count".to_string(), wikilink_count.to_string());
            write_approval_state(&mut node, approval);
            if let Some(h) = scope.history.get(&file.path) {
                h.temporal_keys().write(&mut node.metadata);
            }
            // A working twin of a knowledge page yields: it is kept only where
            // nothing else stands, and is written insert-if-absent like a stub.
            let yields = scope.yields_to_knowledge(&file.path, node.id);
            match nodes.entry(node.id) {
                std::collections::hash_map::Entry::Occupied(mut e) => {
                    // A real authored node upgrades a stub an earlier sibling
                    // materialised; it never clobbers another authored node.
                    if !yields && stub_ids.remove(&node.id) {
                        e.insert(node);
                    }
                }
                std::collections::hash_map::Entry::Vacant(e) => {
                    if yields {
                        stub_ids.insert(node.id);
                    }
                    e.insert(node);
                }
            }
        }

        for edge in parsed.edges {
            edges.entry(edge.id.clone()).or_insert(edge);
        }
    }

    /// Insert quads into the Oxigraph store via spawn_blocking.
    async fn insert_quads_to_store(&self, quads: &[Quad]) -> Result<(), String> {
        let store = Arc::clone(self.onto_repo.store());
        let quads_owned: Vec<Quad> = quads.to_vec();
        tokio::task::spawn_blocking(move || {
            store
                .transaction(|mut tx| {
                    for quad in &quads_owned {
                        tx.insert(quad)?;
                    }
                    Ok(()) as Result<(), oxigraph::store::StorageError>
                })
                .map_err(|e| format!("Oxigraph transaction error: {}", e))
        })
        .await
        .map_err(|e| format!("spawn_blocking join error: {}", e))?
    }

    // ------------------------------------------------------------------
    // SHA1 / SyncConfig persistence via SQLite
    // ------------------------------------------------------------------

    /// Keep a published text for [`Self::update_mirror`], unless the mirror has it already.
    fn keep_for_mirror(&self, path: &str, content: String, scope: SyncScope<'_>) {
        if self.mirror.as_ref().is_some_and(|m| !m.has(path, &content)) {
            let mut read = scope.read.lock().unwrap_or_else(|e| e.into_inner());
            read.insert(path.to_string(), content);
        }
    }

    /// Take the pages the corpus no longer publishes, or no longer has, out of the markdown mirror,
    /// and put the texts this sync read in. A failure is logged: `get_content` checks each copy.
    async fn update_mirror(
        &self,
        before: &std::collections::HashMap<String, String>,
        listing_complete: bool,
        verdicts: &PageVerdicts,
        read: &std::collections::HashMap<String, String>,
    ) {
        let Some(mirror) = &self.mirror else {
            return;
        };
        let followed = match self.get_existing_file_metadata().await {
            Ok(markers) => {
                let after = self.synced(markers);
                mirror
                    .follow(&SyncOutcome {
                        before,
                        after: &after,
                        listing_complete,
                        refused: &|path| verdicts.get(path) == Some(&false),
                        read,
                    })
                    .await
            }
            Err(e) => Err(e),
        };
        let done = match followed {
            Ok(done) => done,
            Err(e) => return warn!("The markdown mirror was not updated: {}", e),
        };
        if done.removed + done.written > 0 {
            info!(
                "Markdown mirror: {} outdated page(s) removed, {} written",
                done.removed, done.written
            );
        }
        if !done.held.is_empty() {
            // The names are those of pages that are no longer public.
            debug!("Outdated in the markdown mirror: {:?}", done.held);
            warn!(
                "Markdown mirror: {} outdated page(s) not removed, and not served",
                done.held.len()
            );
        }
    }

    /// Load the stored record of unpublished pages, for a start before the first sync.
    pub async fn load_withheld_names(&self) -> Result<(), String> {
        if self.serves_views {
            withheld_pages::install(&self.sync_db).await?;
        }
        Ok(())
    }

    /// Put the pages this sync read and does not publish on record, with those it could not read
    /// and the files it does not read at all (`left_out`). A page `read_before` that is not on
    /// record was public, and the graph has its names. Returns the record as it was before.
    async fn record_withheld(
        &self,
        read: impl Iterator<Item = &CorpusPage>,
        left_out: &[String],
        read_before: impl Fn(&str) -> bool,
        scope: SyncScope<'_>,
    ) -> Result<Vec<Withheld>, String> {
        let failed = |e| format!("record of unpublished pages: {}", e);
        let before = self.sync_db.withheld_pages().await.map_err(failed)?;
        let known: std::collections::HashMap<&str, &Withheld> = before
            .iter()
            .map(|row| (row.page.path.as_str(), row))
            .collect();
        let bases = scope.vault.base_paths();
        let mut rows = Vec::new();
        {
            let judged = scope.judged.lock().unwrap_or_else(|e| e.into_inner());
            for file in read {
                let (page, unread) = match judged.get(&file.path) {
                    Some(None) => continue,
                    Some(Some(page)) => (page.clone(), false),
                    None if !known.contains_key(file.path.as_str()) && read_before(&file.path) => {
                        continue
                    }
                    None => (withheld_pages::by_path(&file.path, bases), true),
                };
                rows.push(Withheld {
                    page,
                    unread,
                    gone: false,
                });
            }
        }
        rows.extend(left_out.iter().map(|path| Withheld {
            page: withheld_pages::by_path(path, bases),
            unread: false,
            gone: false,
        }));
        rows.retain(|row| known.get(row.page.path.as_str()) != Some(&row));
        if !rows.is_empty() {
            // Also a sync that reads no page can find some: a file that gives way, one it leaves out.
            // Should they not get on record, it must not pass for complete after a restart either.
            self.sync_db.open_withheld().await.map_err(failed)?;
            self.sync_db.put_withheld(rows).await.map_err(failed)?;
            self.load_withheld_names().await?;
        }
        Ok(before)
    }

    /// Take off the record what this sync published, mark what the corpus no longer has, and note
    /// how far the record goes. `listed` is everything the corpus has, if the listing was complete.
    async fn settle_withheld(
        &self,
        before: &[Withheld],
        listed: Option<(&[CorpusPage], &[String])>,
        reach: Option<Reach>,
        scope: SyncScope<'_>,
    ) -> Result<(), String> {
        let public: Vec<String> = {
            let judged = scope.judged.lock().unwrap_or_else(|e| e.into_inner());
            before
                .iter()
                .map(|row| &row.page.path)
                .filter(|path| matches!(judged.get(*path), Some(None)))
                .cloned()
                .collect()
        };
        let (gone, reach) = match listed {
            Some((files, left_out)) => {
                let there = files.iter().map(|f| f.path.as_str());
                let there = there.chain(left_out.iter().map(String::as_str)).collect();
                let bases = scope.vault.base_paths();
                let gone = withheld_pages::no_longer_there(before, &there, bases);
                (gone, Reach::All)
            }
            None => (Vec::new(), reach.unwrap_or(Reach::Listed)),
        };
        self.sync_db
            .settle_withheld(public, gone, reach)
            .await
            .map_err(|e| e.to_string())?;
        self.load_withheld_names().await
    }

    /// Take the candidates that name a page which is not public or not there any more out of the
    /// co-analysis store (ADR-2280, point 9). Only a failure is reported, in words that do not
    /// depend on what is in the store. `recorded` and `vanished` are as for
    /// [`candidate_erasure::names_held_back`]. Returns whether all of it was done.
    async fn erase_candidates(
        &self,
        store: &SqliteCandidateRepository,
        scope: SyncScope<'_>,
        (recorded, vanished): (&std::collections::HashMap<String, String>, &[String]),
        still_there: Option<std::collections::BTreeSet<String>>,
        stats: &mut SyncStatistics,
    ) -> bool {
        let record = self.sync_db.withheld_pages().await;
        let record_read = record.is_ok();
        let held_back = {
            let judged = scope.judged.lock().unwrap_or_else(|e| e.into_inner());
            // Without the record, what this sync judged itself still goes.
            candidate_erasure::names_held_back(
                &judged,
                &record.unwrap_or_default(),
                recorded,
                vanished,
                scope.vault.base_paths(),
            )
        };
        let erased = candidate_erasure::erase_after_sync(Some(store), held_back, still_there).await;
        if erased.is_err() || !record_read {
            const NOTE: &str = "co-analysis store: the check after the sync did not finish; the \
                                next sync repeats it";
            warn!("Corpus sync: {NOTE}");
            stats.errors.push(NOTE.to_string());
            return false;
        }
        // It is left for an administrator: only they can say whether a verdict on it matters.
        if store.has_unreadable().await == Ok(true) {
            const NOTE: &str = "co-analysis store: something in it cannot be read and is shown to \
                                nobody; it stays there";
            warn!("Corpus sync: {NOTE}");
            stats.errors.push(NOTE.to_string());
        }
        true
    }

    async fn get_existing_file_metadata(
        &self,
    ) -> Result<std::collections::HashMap<String, String>, String> {
        info!("[SHA1] Querying SQLite for existing file SHA1 hashes");

        let map = self
            .sync_db
            .get_file_sha1s()
            .await
            .map_err(|e| format!("SQLite query error: {}", e))?;

        info!("[SHA1] Found {} existing SHA1 hashes", map.len());
        Ok(map)
    }

    /// Whether earlier syncs published some of `files` and `graph` has not one of them. A page counts
    /// as published if it was read and is not on the record of the unpublished ones, so a corpus
    /// without a public page is no reason to read it again at every start.
    async fn has_none_of_its_pages(
        &self,
        graph: &visionclaw_domain::models::graph::GraphData,
        files: &[CorpusPage],
        recorded: &std::collections::HashMap<String, String>,
        node_id: impl Fn(&str) -> Option<u32>,
    ) -> Result<bool, String> {
        let withheld = self.sync_db.withheld_pages().await;
        let withheld = withheld.map_err(|e| format!("record of unpublished pages: {e}"))?;
        let withheld: std::collections::HashSet<&str> =
            withheld.iter().map(|row| row.page.path.as_str()).collect();
        let published: std::collections::HashSet<u32> = files
            .iter()
            .map(|f| f.path.as_str())
            .filter(|path| recorded.get(*path).is_some_and(|marker| !marker.is_empty()))
            .filter(|path| !withheld.contains(path))
            .filter_map(node_id)
            .collect();
        Ok(!published.is_empty() && !graph.nodes.iter().any(|n| published.contains(&n.id)))
    }

    /// Record what this sync settled: each page's marker, the pages that left
    /// the corpus, the publication rule all of it was judged by, the source it
    /// came from, and last that neither a full sync nor a refill is unfinished.
    async fn record_outcome(
        &self,
        marks: &[(String, String)],
        vanished: &[String],
        publication_rule: &str,
    ) -> Result<(), String> {
        info!("[SHA1] Updating {} file SHA1 hashes in SQLite", marks.len());
        let failed = |e| format!("SQLite update error: {}", e);
        self.sync_db
            .upsert_file_sha1s(marks)
            .await
            .map_err(failed)?;
        self.sync_db
            .remove_file_sha1s(vanished)
            .await
            .map_err(failed)?;
        self.sync_db
            .set_sync_config(PUBLICATION_RULE_KEY, publication_rule)
            .await
            .map_err(failed)?;
        self.sync_db
            .set_sync_config(SOURCE_IDENTITY_KEY, &self.source.describe().identity())
            .await
            .map_err(failed)?;
        self.sync_db
            .set_sync_config(FULL_SYNC_UNFINISHED_KEY, "0")
            .await
            .map_err(failed)
    }

    /// Detect a change of corpus source (kind, location or base paths) and
    /// clear stale data when it changed. Returns true on a change, which
    /// forces a full re-sync — a store built from one source is never topped
    /// up incrementally from another.
    async fn detect_and_handle_base_path_change(&self) -> bool {
        let current_identity = self.source.describe().identity();

        let stored_identity = match self.sync_db.get_sync_config(SOURCE_IDENTITY_KEY).await {
            Ok(val) => val,
            Err(e) => {
                warn!("Failed to read sync config: {}", e);
                None
            }
        };

        let changed = match &stored_identity {
            Some(stored) if stored == &current_identity => false,
            Some(stored) => {
                info!(
                    "Corpus source changed: '{}' -> '{}' — clearing stale data",
                    stored, current_identity
                );
                true
            }
            None => {
                info!(
                    "First sync run for this store — recording corpus source '{}'",
                    current_identity
                );
                false
            }
        };

        if changed {
            if let Err(e) = self.clear_stale_data().await {
                error!("Failed to clear stale data: {}", e);
            }
        }

        // `record_outcome` names a new source. Until then the graph is still of the old one, and
        // the next sync must find the change again if this one fails.
        let of_the_graph = stored_identity
            .filter(|_| changed)
            .unwrap_or(current_identity);
        if let Err(e) = self
            .sync_db
            .set_sync_config(SOURCE_IDENTITY_KEY, &of_the_graph)
            .await
        {
            warn!("Failed to save the corpus source identity: {}", e);
        }

        changed
    }

    /// Clear all stale data when switching to a different corpus source.
    /// Clears Oxigraph ontology graph (actual RDF data) and SQLite sync metadata.
    async fn clear_stale_data(&self) -> Result<(), String> {
        info!("Clearing stale data for fresh ingest");

        // Clear Oxigraph ontology graph (real RDF data, not metadata).
        // SILENT: a store without that graph is no error, and the records below must go too.
        let update = format!("CLEAR SILENT GRAPH <{GRAPH_ONTOLOGY}>");
        let store = Arc::clone(self.onto_repo.store());
        tokio::task::spawn_blocking(move || {
            store
                .update(&update)
                .map_err(|e| format!("SPARQL clear error: {}", e))
        })
        .await
        .map_err(|e| format!("join error: {}", e))??;

        // Clear SQLite sync metadata (file hashes + config).
        self.sync_db
            .clear_sync_metadata()
            .await
            .map_err(|e| format!("SQLite clear error: {}", e))
    }

    // ------------------------------------------------------------------
    // Dead-code-safe filter helpers (kept for future use)
    // ------------------------------------------------------------------
}

// ------------------------------------------------------------------
// Free functions
// ------------------------------------------------------------------

/// Repo path -> whether the §V4 gate admitted the page, for the pages a sync
/// read and stored. A page that failed on the way is absent.
type PageVerdicts = std::collections::HashMap<String, bool>;

/// What decides whether a page is public.
#[derive(Clone, Copy)]
struct Gate<'a> {
    base_paths: &'a [String],
    vocabulary: Option<&'a Vocabulary>,
}

impl Gate<'_> {
    /// Whether `process_fetched_file` puts the page at `path` in the graph.
    fn admits(self, content: &str, path: &str) -> bool {
        let rules = visionclaw_domain::vault::Rules::for_path(path, self.vocabulary);
        parse_page(content, path, self.base_paths).is_ok() && page_is_kg_included(content, rules)
    }

    /// What the page at `path` is as a claimant of a node. Frontmatter that is opened and never
    /// closed is a typing error too: the parsers take it for body text.
    fn standing(self, content: &str, path: &str) -> Standing {
        let rules = visionclaw_domain::vault::Rules::for_path(path, self.vocabulary);
        let first = content.trim_start_matches('\u{feff}').lines().next();
        let never_closed =
            first == Some("---") && vault_core::frontmatter::split(content).yaml.is_none();
        if never_closed || parse_page(content, path, self.base_paths).is_err() {
            return Standing::Unreadable;
        }
        let page = visionclaw_domain::vault::parse(content, rules);
        match (page.public, page.is_kg_included()) {
            (true, _) => Standing::Public,
            (false, true) => Standing::HiddenClass,
            (false, false) => Standing::Private,
        }
    }
}

/// Whether the page is published, not only admitted: a formal class is admitted
/// whatever its publication key says.
fn page_is_public(content: &str, rules: visionclaw_domain::vault::Rules) -> bool {
    visionclaw_domain::vault::parse(content, rules).public
}

/// The pages whose change marker is not the recorded one.
///
/// Keyed on the full repo path, NOT the basename: the base paths share hundreds
/// of basenames, and a shared key makes each pair overwrite the other's marker
/// every sync, so those files would be processed for ever.
fn changed_files(
    files: &[CorpusPage],
    recorded: &std::collections::HashMap<String, String>,
) -> Vec<CorpusPage> {
    files
        .iter()
        .filter(|f| recorded.get(&f.path) != Some(&f.change_marker) || f.change_marker.is_empty())
        .cloned()
        .collect()
}

/// Nodes of files that neither the listing nor the records know. The records were lost or restored
/// from an older copy, and the file has been deleted since: no sync would miss it.
#[derive(Debug, Default, PartialEq)]
struct Forgotten {
    gone: Vec<u32>,
    /// How many nodes with a token still have a file.
    claimed: usize,
}

impl Forgotten {
    /// Only a node with a token is known to be a file's. `claimed` are the nodes of the files that
    /// are listed or recorded.
    fn among(
        nodes: &[visionclaw_domain::models::node::Node],
        known_tokens: &std::collections::HashSet<&str>,
        claimed: &std::collections::HashSet<u32>,
    ) -> Self {
        let mut found = Self::default();
        for node in nodes {
            match node.metadata.get(FILE_TOKEN_KEY) {
                None => {}
                Some(_) if claimed.contains(&node.id) => found.claimed += 1,
                Some(token) if known_tokens.contains(token.as_str()) => {}
                Some(_) => found.gone.push(node.id),
            }
        }
        found
    }

    /// Leave them in the graph and say why.
    fn left(self, stats: &mut SyncStatistics, why: &str) -> Vec<u32> {
        let note = format!(
            "{} node(s) of files that are not known any more stay in the graph: {why}. A full sync \
             replaces the graph",
            self.gone.len()
        );
        warn!("Corpus sync: {note}");
        stats.errors.push(note);
        Vec::new()
    }
}

/// Whether each base path has a page. One without may just not be mounted.
fn every_base_lists(files: &[CorpusPage], base_paths: &[String]) -> bool {
    base_paths.iter().all(|base| {
        let base = base.trim_matches('/');
        files.iter().any(|f| {
            let path = f.path.trim_start_matches("./").trim_start_matches('/');
            base.is_empty() || path.strip_prefix(base).is_some_and(|p| p.starts_with('/'))
        })
    })
}

/// Recorded pages that `files` does not name, whatever the reason.
fn unlisted_pages(
    recorded: &std::collections::HashMap<String, String>,
    files: &[CorpusPage],
    base_paths: &[String],
) -> Vec<String> {
    let listed: std::collections::HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
    let mut unlisted: Vec<String> = recorded
        .keys()
        .filter(|path| !listed.contains(path.as_str()))
        .filter(|path| {
            visionclaw_domain::vault::page_name_from_repo_path(path, base_paths).is_some()
        })
        .cloned()
        .collect();
    unlisted.sort_unstable();
    unlisted
}

/// Recorded pages the corpus no longer lists. A base path that lists no page at
/// all is taken as not mounted (the local source allows that), so its pages
/// are left alone.
fn vanished_pages(
    recorded: &std::collections::HashMap<String, String>,
    files: &[CorpusPage],
    base_paths: &[String],
) -> Vec<String> {
    let base_of = |path: &str| {
        let path = path.trim_start_matches("./").trim_start_matches('/');
        base_paths.iter().position(|b| {
            let b = b.trim_matches('/');
            b.is_empty()
                || path
                    .strip_prefix(b)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    };
    let listed: std::collections::HashSet<&str> = files.iter().map(|f| f.path.as_str()).collect();
    let mounted: std::collections::HashSet<usize> =
        files.iter().filter_map(|f| base_of(&f.path)).collect();
    let mut gone: Vec<String> = recorded
        .keys()
        .filter(|path| !listed.contains(path.as_str()))
        .filter(|path| base_of(path).is_some_and(|b| mounted.contains(&b)))
        .cloned()
        .collect();
    gone.sort_unstable();
    gone
}

/// The ADR-2040 §V4 inclusion gate, shared by the ontology and plain paths:
/// frontmatter `public: true`, or a non-empty `owl-class`. Absence of both
/// means private — the working-graph gate excludes it.
///
/// Delegates to `visionclaw_domain::vault`, the single parsing entry point.
/// Only frontmatter counts; a `public:: true` line is body text.
/// Co-citation springs by page pair: the summed legacy weight and the shared targets with their
/// referrer counts.
type CociteSprings = std::collections::HashMap<(u32, u32), (f32, Vec<(u32, usize)>)>;

/// Edge metadata of a co-citation spring: the shared targets and their referrer counts, which
/// the evidence weighting stage reads (ADR-2204 D3). The edge `weight` is unchanged.
fn cocite_metadata(mut targets: Vec<(u32, usize)>) -> std::collections::HashMap<String, String> {
    targets.sort_unstable();
    targets.dedup();
    std::collections::HashMap::from([(
        visionclaw_domain::weighting::COCITE_TARGETS_KEY.to_string(),
        visionclaw_domain::weighting::format_cocite_targets(&targets),
    )])
}

/// The §V4 gate over one page under the rules of its vault and vocabulary
/// ([`SyncScope::rules_for`]). There is no context-free reading of "public".
fn page_is_kg_included(content: &str, rules: visionclaw_domain::vault::Rules) -> bool {
    visionclaw_domain::vault::parse(content, rules).is_kg_included()
}

/// Node-metadata key carrying the page's declared OKF ontology type.
///
/// Present ⇔ the page is part of the governed ontology bundle. Absence is what
/// keeps a `working/` page — an `Episode`, a `Note`, a `Draft Concept` — out of
/// the classes and axioms handed to Whelk, however public it is and whatever
/// IRI its quads mint.
pub(crate) const ONTOLOGY_TYPE_KEY: &str = "ontology_type";

/// `true` for a page under the `knowledge/` vault root.
pub(crate) fn is_knowledge_path(repo_path: &str) -> bool {
    repo_path
        .trim_start_matches("./")
        .trim_start_matches('/')
        .starts_with(ONTOLOGY_VAULT_PREFIX)
}

/// What one sync run resolves every page against. Bundled because each
/// per-file function needs all three, and passing them separately pushed
/// those functions past a readable arity.
#[derive(Clone, Copy)]
struct SyncScope<'a> {
    /// The §V1 identity index and the configured base paths.
    vault: visionclaw_domain::vault::VaultContext<'a>,
    /// Node ids that have a `knowledge/` page behind them, from the full
    /// listing.
    knowledge_ids: &'a std::collections::HashSet<u32>,
    /// The corpus vocabulary, when the source supplies one.
    vocabulary: Option<&'a Vocabulary>,
    /// The opt-in Jev metadata suggester (VC-21-S1-01); `None` unless
    /// `VISIONCLAW_JEV_INGEST_SUGGEST=1` resolves an endpoint. Draft output
    /// only: it never alters what the ingest path produces.
    jev: Option<&'a visionclaw_jev::ingest::Suggester>,
    /// Commit history per page path, when the source can read it (ADR-2184/2185 temporal
    /// keys). A page absent from it gets no temporal keys.
    history: &'a crate::services::corpus_source::HistoryMap,
    /// Who is a human reviewer; `None` when the roster did not load, and then no
    /// approval state is worked out.
    roster: Option<&'a vault_core::roster::Roster>,
    /// The token of each file, by path.
    file_tokens: &'a std::collections::HashMap<String, String>,
    known_tokens: &'a std::collections::HashSet<&'a str>,
    /// The nodes with a class as they were before this sync.
    before: &'a std::collections::HashMap<u32, &'a visionclaw_domain::models::node::Node>,
    /// The nodes that more than one file, listed or recorded, comes out at.
    contested: &'a std::collections::HashSet<u32>,
    /// The published texts this sync read that the markdown mirror does not have, by path.
    read: &'a std::sync::Mutex<std::collections::HashMap<String, String>>,
    /// The names of the pages this sync read, by path; none for a public page.
    judged: &'a std::sync::Mutex<withheld_pages::Judged>,
}

impl SyncScope<'_> {
    /// Note on `node` which file it is from.
    fn sign(&self, node: &mut visionclaw_domain::models::node::Node, repo_path: &str) {
        if let Some(token) = self.file_tokens.get(repo_path) {
            node.metadata
                .insert(FILE_TOKEN_KEY.to_string(), token.clone());
        }
    }

    /// The class that has to go before `node` is written over the stored one: another file gave it,
    /// or the page has another class now. A stored node without a known token is from before there
    /// were any, or the record of them was lost. Then only a node that several files come out at is
    /// in doubt.
    fn class_left_behind(&self, node: &visionclaw_domain::models::node::Node) -> Option<&str> {
        let old = self.before.get(&node.id)?;
        let token_then = old.metadata.get(FILE_TOKEN_KEY);
        let other_file = match token_then {
            Some(token) if self.known_tokens.contains(token.as_str()) => {
                token_then != node.metadata.get(FILE_TOKEN_KEY)
            }
            _ => self.contested.contains(&node.id),
        };
        let iri = old.owl_class_iri.as_deref()?;
        (other_file || node.owl_class_iri.as_deref() != Some(iri)).then_some(iri)
    }

    /// The publication rules for the page at `repo_path`: `visibility` for a
    /// `working/` page, `public: true` for every other page and for a source
    /// that supplies no vocabulary (ontomark's `is_public_in`). A vocabulary
    /// that will not load, or is too old, stops the sync before this.
    fn rules_for(&self, repo_path: &str) -> visionclaw_domain::vault::Rules {
        visionclaw_domain::vault::Rules::for_path(repo_path, self.vocabulary)
    }

    /// A page outside `knowledge/` whose node id a knowledge page also owns
    /// yields to it: the knowledge page is the governed record of that
    /// identity (PRD-sovereign-corpus Q16).
    fn yields_to_knowledge(&self, repo_path: &str, node_id: u32) -> bool {
        !is_knowledge_path(repo_path) && self.knowledge_ids.contains(&node_id)
    }
}

/// Copy a class page's frontmatter scalars onto its graph node: the display
/// and filter signals the client reads (`domain`, `quality_score`,
/// `maturity`), the definition (the body's leading paragraph, where
/// `vault migrate` placed it), and the page's source identity.
fn enrich_node_from_frontmatter(
    node: &mut visionclaw_domain::models::node::Node,
    parsed: &ParsedPage,
    identity: &str,
    content: &str,
) {
    let fm = &parsed.page.frontmatter;
    node.metadata
        .insert("source_file".to_string(), format!("{identity}.md"));
    node.metadata
        .insert("file_size".to_string(), content.len().to_string());
    node.file_size = content.len() as u64;
    node.metadata.insert(
        "owl_type".to_string(),
        if parsed.entity.kind == EntityKind::OntologyIndividual {
            "Individual"
        } else {
            "Class"
        }
        .to_string(),
    );
    if let Some(domain) = crate::services::page_parser::written_domain(fm) {
        node.group = Some(domain.clone());
        node.metadata
            .insert("source_domain".to_string(), domain.clone());
        node.metadata.insert("domain".to_string(), domain);
    }
    if let Some(maturity) = fm.text("maturity").filter(|m| !m.trim().is_empty()) {
        node.metadata.insert("maturity".to_string(), maturity);
    }
    if let Some(quality) = fm.number("quality").filter(|q| q.is_finite()) {
        let quality = quality.clamp(0.0, 1.0) as f32;
        node.metadata
            .insert("quality_score".to_string(), quality.to_string());
        node.size = Some(0.5 + quality * 1.5); // range 0.5-2.0
        node.weight = Some(quality);
    }
    let definition = parsed.page.leading_paragraph();
    if !definition.is_empty() {
        node.metadata.insert("definition".to_string(), definition);
    }
    let aliases = [fm.strings("aliases"), fm.strings("alias")].concat();
    if !aliases.is_empty() {
        node.metadata.insert(
            visionclaw_domain::utils::visibility_filter::ALIASES_KEY.to_string(),
            serde_json::json!(aliases).to_string(),
        );
    }
}

/// The node id of a domain's navigation root, derived from its slug.
///
/// Domain roots used to take `Node::default()`'s process-local counter, so
/// every server process minted a fresh set of roots and the store kept every
/// previous set beside it (16 roots and 12,808 spokes on 2 Oct). Deriving
/// the id the way page ids are derived (`NodeIdHasher::derive_id` over the
/// canonical slug of `domain-root-<slug>`) gives each domain one root id in
/// every process, so a re-sync reconciles the root in place.
pub fn domain_root_node_id(slug: &str) -> u32 {
    use visionclaw_ontology::services::canonical_iri::{slugify, NodeIdHasher};
    NodeIdHasher::derive_id(&slugify(&format!("domain-root-{slug}")))
}

/// Whether a stored node is a domain navigation root. `node_type` does not
/// survive the Oxigraph round trip; the `type` metadata key does, so both are
/// accepted.
fn is_domain_root(node: &visionclaw_domain::models::node::Node) -> bool {
    node.node_type.as_deref() == Some("domain_root")
        || node.metadata.get("type").map(String::as_str) == Some("domain_root")
}

/// The root node a populated domain should have, at its derived id.
fn domain_root_node(slug: &str, label: &str) -> visionclaw_domain::models::node::Node {
    let mut root = visionclaw_domain::models::node::Node::new_with_id(
        format!("domain-root-{}", slug),
        Some(domain_root_node_id(slug)),
    );
    root.label = label.to_string();
    root.node_type = Some("domain_root".to_string());
    root.group = Some(slug.to_string());
    root.size = Some(3.0);
    root.weight = Some(1.0);
    root.owl_class_iri = Some(crate::uri::ngm::domain_iri(slug));
    root.metadata
        .insert("type".to_string(), "domain_root".to_string());
    // System-derived navigation, not user content: it names only a domain
    // already on every member's metadata. Without this ADR-050 hides the root
    // from every non-owner, which gates whole-graph analytics onto the CPU view
    // path and leaves the wire's community/centrality fields at zero.
    root.metadata
        .insert("public".to_string(), "true".to_string());
    root
}

/// The store writes [`plan_domain_roots`] asks for. Applying it to the graph
/// it was planned from yields exactly one root per populated domain, at
/// [`domain_root_node_id`], with exactly one `domain_member` spoke per member.
#[derive(Debug, Default)]
pub(crate) struct DomainRootPlan {
    /// Root nodes that are absent or differ from what their domain needs.
    pub roots_to_write: Vec<visionclaw_domain::models::node::Node>,
    /// Stale roots (counter-minted or for an emptied domain), plus any live
    /// root that is about to be rewritten, since an Oxigraph insert appends
    /// triples rather than replacing them.
    pub nodes_to_remove: Vec<u32>,
    /// Edge ids (full IRIs, as `load_graph` returns them) of every edge on a
    /// stale root and every spoke on a live root that is not wanted:
    /// `hierarchical`-labelled, duplicated, or to a node no longer a member.
    pub edges_to_remove: Vec<String>,
    /// Missing `domain_member` spokes.
    pub edges_to_add: Vec<Edge>,
    /// Populated domains, which is the number of roots after the plan applies.
    pub live_roots: usize,
}

impl DomainRootPlan {
    fn is_noop(&self) -> bool {
        self.roots_to_write.is_empty()
            && self.nodes_to_remove.is_empty()
            && self.edges_to_remove.is_empty()
            && self.edges_to_add.is_empty()
    }
}

/// Reconcile the stored domain roots against the domains the graph's nodes
/// populate. Pure: the caller applies the plan.
///
/// Membership is a node's `group`; roots are never members, not even of
/// their own domain (a root's `group` is its slug, which is how every
/// pre-2-Oct root became a member of the next process's root).
///
/// `enabled` is the stored `qualityGates.materialiseDomainRoots` (ADR-2192).
/// Off, no domain is live, so every stored root is stale: the plan removes the
/// roots and every edge on them, and writes nothing.
pub(crate) fn plan_domain_roots(
    graph: &visionclaw_domain::models::graph::GraphData,
    enabled: bool,
) -> DomainRootPlan {
    use std::collections::{BTreeSet, HashMap, HashSet};

    let mut members: HashMap<&str, BTreeSet<u32>> = HashMap::new();
    for node in graph.nodes.iter().filter(|n| !is_domain_root(n)) {
        if let Some(group) = node.group.as_deref() {
            if let Some(&(slug, _)) = vault_core::domains::DOMAIN_ROOTS
                .iter()
                .find(|(slug, _)| *slug == group)
            {
                members.entry(slug).or_default().insert(node.id);
            }
        }
    }

    let stored: HashMap<u32, &visionclaw_domain::models::node::Node> = graph
        .nodes
        .iter()
        .filter(|n| is_domain_root(n))
        .map(|n| (n.id, n))
        .collect();

    let mut plan = DomainRootPlan::default();
    // live root id -> the members its spokes must reach
    let mut live: HashMap<u32, &BTreeSet<u32>> = HashMap::new();
    for &(slug, label) in vault_core::domains::DOMAIN_ROOTS {
        if !enabled {
            break;
        }
        let Some(m) = members.get(slug).filter(|m| !m.is_empty()) else {
            continue;
        };
        let want = domain_root_node(slug, label);
        match stored.get(&want.id) {
            Some(have)
                if have.label == want.label
                    && have.group == want.group
                    && have.metadata_id == want.metadata_id
                    && have.owl_class_iri == want.owl_class_iri
                    && have.metadata.get("public") == want.metadata.get("public") => {}
            Some(_) => {
                plan.nodes_to_remove.push(want.id);
                plan.roots_to_write.push(want.clone());
            }
            None => plan.roots_to_write.push(want.clone()),
        }
        live.insert(want.id, m);
    }
    plan.live_roots = live.len();

    let stale: HashSet<u32> = stored
        .keys()
        .copied()
        .filter(|id| !live.contains_key(id))
        .collect();
    let mut stale_sorted: Vec<u32> = stale.iter().copied().collect();
    stale_sorted.sort_unstable();
    plan.nodes_to_remove.extend(stale_sorted);

    // (root, member) -> the IRI of the spoke kept for it
    let mut reached: HashMap<(u32, u32), &str> = HashMap::new();
    for edge in &graph.edges {
        if stale.contains(&edge.source) || stale.contains(&edge.target) {
            plan.edges_to_remove.push(edge.id.clone());
            continue;
        }
        let Some(want) = live.get(&edge.source) else {
            continue;
        };
        // Only spoke-shaped edges belong to this reconciliation; anything a
        // future producer hangs off a root with real provenance is left alone.
        let spoke_shaped = edge.owl_property_iri.is_none()
            && matches!(
                edge.edge_type.as_deref(),
                Some(DOMAIN_MEMBER_EDGE_TYPE) | Some("hierarchical")
            );
        if !spoke_shaped {
            continue;
        }
        let key = (edge.source, edge.target);
        let keep = edge.edge_type.as_deref() == Some(DOMAIN_MEMBER_EDGE_TYPE)
            && want.contains(&edge.target)
            && !reached.contains_key(&key);
        if keep {
            reached.insert(key, edge.id.as_str());
        } else {
            plan.edges_to_remove.push(edge.id.clone());
        }
    }

    // Removal is by IRI. An insert over an existing IRI appends triples, so
    // one IRI can load as two edges: if a kept spoke shares its IRI with one
    // being removed, the removal takes it too, and it must be written again.
    let removed: HashSet<&str> = plan.edges_to_remove.iter().map(String::as_str).collect();
    reached.retain(|_, iri| !removed.contains(iri));
    plan.edges_to_remove.sort_unstable();
    plan.edges_to_remove.dedup();

    let mut live_ids: Vec<u32> = live.keys().copied().collect();
    live_ids.sort_unstable();
    for root_id in live_ids {
        for &member in live[&root_id] {
            if !reached.contains_key(&(root_id, member)) {
                plan.edges_to_add
                    .push(domain_membership_edge(root_id, member));
            }
        }
    }
    plan
}

/// The edge joining a synthetic domain root to one of its member pages.
///
/// Labelled [`DOMAIN_MEMBER_EDGE_TYPE`], not `hierarchical`: membership is not
/// subsumption, so the DAG ranker, the fold ladder and the edge palette must
/// not read it as a subclass edge (ADR-2035, amended 2026-10-02).
pub(crate) fn domain_membership_edge(root_id: u32, member_id: u32) -> Edge {
    Edge {
        id: format!("domain_{}_{}", root_id, member_id),
        source: root_id,
        target: member_id,
        weight: RelationSchema::builtin().producer_weight(Producer::DomainSpoke),
        edge_type: Some(DOMAIN_MEMBER_EDGE_TYPE.to_string()),
        owl_property_iri: None,
        metadata: None,
        provenance: Some(visionclaw_domain::models::edge::EdgeProvenance::Derived),
    }
}

// ---------------------------------------------------------------------------
// The domain of a page (ADR-2255). It colours the node, hangs it on its domain
// root and feeds the layout's domain forces, so a wrong one shows.
// ---------------------------------------------------------------------------

/// Words in a path or title that point to a domain, as `(slug, words)`; the first match wins. A word
/// of up to three letters must stand alone (or in the plural), a longer one may be the start of a
/// word: `robot` finds "robotics", `rag` does not find "storage".
const DOMAIN_WORDS: &[(&str, &[&str])] = &[
    (
        "spatial-computing",
        &[
            "spatial", "xr", "ar", "vr", "webxr", "babylon", "render", "hologra", "godot",
        ],
    ),
    (
        "artificial-intelligence",
        &[
            "ai",
            "agent",
            "llm",
            "ml",
            "neural",
            "transformer",
            "rag",
            "embedding",
            "reasoner",
            "reasoning",
        ],
    ),
    (
        "blockchain",
        &["blockchain", "nostr", "crypto", "ledger", "web3", "wallet"],
    ),
    (
        "robotics",
        &["robot", "actuator", "sensor", "drone", "kinematic", "motor"],
    ),
    (
        "distributed-collaboration",
        &[
            "collab",
            "federation",
            "mesh",
            "p2p",
            "sync",
            "forum",
            "social",
            "swarm",
        ],
    ),
    (
        "infrastructure",
        &[
            "infra", "deploy", "docker", "server", "network", "storage", "pipeline", "build",
        ],
    ),
];

/// The domain a page's path and title point to, if any.
fn guess_domain(file_path: &str, label: &str) -> Option<&'static str> {
    let text = format!("{file_path} {label}").to_lowercase();
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let points_to = |sign: &str| {
        words.iter().any(|w| match w.strip_prefix(sign) {
            Some(rest) => sign.len() > 3 || matches!(rest, "" | "s"),
            None => false,
        })
    };
    DOMAIN_WORDS
        .iter()
        .find(|(_, signs)| signs.iter().any(|s| points_to(s)))
        .map(|(slug, _)| *slug)
}

/// Give a page its domain: the one its author wrote, else the one its path and title point to, else
/// none. A page without one has no line to a domain root and the neutral colour.
fn settle_domain(node: &mut visionclaw_domain::models::node::Node, file_path: &str) {
    let written = node
        .metadata
        .get("source_domain")
        .filter(|d| !d.trim().is_empty())
        .cloned();
    let Some(domain) = written.or_else(|| guess_domain(file_path, &node.label).map(str::to_string))
    else {
        return;
    };
    for key in ["source_domain", "domain"] {
        node.metadata.insert(key.to_string(), domain.clone());
    }
    node.group = Some(domain);
}

#[cfg(test)]
mod page_domain_tests {
    use super::*;

    #[test]
    fn a_guess_needs_a_word_that_points_to_the_domain() {
        for (title, domain) in [
            ("Robotics overview", Some("robotics")),
            ("AI in practice", Some("artificial-intelligence")),
            ("Comparing LLMs", Some("artificial-intelligence")),
            ("Object storage", Some("infrastructure")), // not RAG
            ("Fragments of HTML", None),                // neither RAG nor ML
            ("Solar-powered garden", None),             // not AR
            ("Supply chain risk", None),                // not a blockchain
            ("Articles on aircraft", None),             // neither AR nor AI
            ("Reasons to walk", None),
            ("Reading list", None),
        ] {
            let path = format!("knowledge/{title}.md");
            assert_eq!(guess_domain(&path, title), domain, "{title}");
        }
    }
}

#[cfg(test)]
mod domain_root_plan_tests {
    //! `plan_domain_roots` is the whole decision; the async wrapper only
    //! applies it. Each test builds a stored graph, plans, applies the plan
    //! in memory the way Oxigraph would (remove by IRI, then insert), and
    //! checks the one-root-one-spoke invariant.
    use super::*;
    use visionclaw_domain::models::graph::GraphData;
    use visionclaw_domain::models::node::Node;

    const SLUG: &str = "infrastructure";

    fn page(id: u32) -> Node {
        let mut n = Node::new_with_id(format!("page-{id}"), Some(id));
        n.group = Some(SLUG.to_string());
        n
    }

    fn legacy_root(id: u32) -> Node {
        let mut n = Node::new_with_id(format!("domain-root-{SLUG}"), Some(id));
        n.label = "Infrastructure".to_string();
        n.group = Some(SLUG.to_string());
        n.metadata
            .insert("type".to_string(), "domain_root".to_string());
        n
    }

    /// An edge as `load_graph` returns it: `id` is the full stored IRI.
    fn loaded(source: u32, target: u32, label: &str) -> Edge {
        let bare = format!("domain_{source}_{target}");
        Edge {
            id: crate::uri::ngm::edge_iri(source, target, &bare),
            source,
            target,
            weight: 1.5,
            edge_type: Some(label.to_string()),
            owl_property_iri: None,
            metadata: None,
            provenance: None,
        }
    }

    fn apply(mut g: GraphData, plan: &DomainRootPlan) -> GraphData {
        g.edges.retain(|e| !plan.edges_to_remove.contains(&e.id));
        g.nodes.retain(|n| !plan.nodes_to_remove.contains(&n.id));
        g.nodes.extend(plan.roots_to_write.iter().cloned());
        g.edges.extend(plan.edges_to_add.iter().map(|e| {
            let mut e = e.clone();
            e.id = crate::uri::ngm::edge_iri(e.source, e.target, &e.id);
            e
        }));
        g
    }

    /// ADR-2192: with `materialiseDomainRoots` off, a graph that has a live
    /// root and its spokes reconciles to none: the root and every edge on it
    /// go, nothing is written, and the next plan is a no-op.
    #[test]
    fn switched_off_domain_roots_are_purged_with_their_spokes() {
        let mut g = GraphData::new();
        g.nodes.extend([page(1), page(2)]);
        let g = apply(g.clone(), &plan_domain_roots(&g, true));
        let root_id = domain_root_node(SLUG, "Infrastructure").id;
        assert!(g.nodes.iter().any(|n| n.id == root_id), "on: root written");
        assert_eq!(
            g.edges.iter().filter(|e| e.source == root_id).count(),
            2,
            "on: one spoke per member"
        );

        let off = plan_domain_roots(&g, false);
        assert_eq!(off.live_roots, 0);
        assert!(off.roots_to_write.is_empty() && off.edges_to_add.is_empty());
        assert_eq!(off.nodes_to_remove, vec![root_id]);
        let g = apply(g, &off);
        assert!(g.nodes.iter().all(|n| n.id != root_id), "off: root purged");
        assert!(
            g.edges
                .iter()
                .all(|e| e.source != root_id && e.target != root_id),
            "off: spokes purged"
        );
        assert!(plan_domain_roots(&g, false).is_noop(), "off is stable");
        assert_eq!(g.nodes.len(), 2, "members untouched");
    }

    /// A domain root is system-derived navigation, not user content: it must
    /// be public so a caller who sees every user page also sees every node, and
    /// the whole-graph GPU analytics writer is chosen for them (ADR-060).
    #[test]
    fn domain_roots_are_public_and_do_not_gate_a_caller_who_sees_all_content() {
        use crate::handlers::graph_access::gate_for_graph_with;
        use std::sync::Arc;
        let public_page = |id| {
            let mut n = page(id);
            n.metadata.insert("public".to_string(), "true".to_string());
            n
        };
        let mut g = GraphData::new();
        g.nodes.extend([public_page(1), public_page(2)]);
        let g = apply(g.clone(), &plan_domain_roots(&g, true));
        let root_id = domain_root_node(SLUG, "Infrastructure").id;
        let root = g.nodes.iter().find(|n| n.id == root_id).expect("root");
        assert_eq!(
            root.metadata.get("public").map(String::as_str),
            Some("true")
        );
        assert!(
            gate_for_graph_with(&Arc::new(g.clone()), Some("someone"), true).is_none(),
            "roots alone must not hide a node from anyone"
        );

        // A genuinely private user page still gates.
        let mut g = g;
        g.nodes[0].metadata.remove("public");
        g.nodes[0]
            .metadata
            .insert("owner_pubkey".to_string(), "owner".to_string());
        let g = Arc::new(g);
        assert!(gate_for_graph_with(&g, Some("someone"), true).is_some());
        assert!(gate_for_graph_with(&g, Some("owner"), true).is_none());
    }

    /// A root stored before roots were public is rewritten in place.
    #[test]
    fn a_stored_non_public_root_is_rewritten_public() {
        let mut g = GraphData::new();
        let mut root = domain_root_node(SLUG, "Infrastructure");
        root.metadata.remove("public");
        g.nodes.extend([page(1), root]);
        let plan = plan_domain_roots(&g, true);
        let want = domain_root_node(SLUG, "Infrastructure").id;
        assert_eq!(plan.nodes_to_remove, vec![want]);
        assert_eq!(plan.roots_to_write.len(), 1);
        let g = apply(g, &plan);
        assert!(plan_domain_roots(&g, true).roots_to_write.is_empty());
    }

    /// ADR-2021: minting goes through `uri::ngm`, and the persisted bytes are
    /// exactly what the pre-typed `format!` sites wrote.
    #[test]
    fn domain_spoke_is_derived_provenance() {
        use visionclaw_domain::models::edge::EdgeProvenance;
        assert_eq!(
            domain_membership_edge(1, 2).provenance,
            Some(EdgeProvenance::Derived)
        );
    }

    #[test]
    fn domain_root_and_edge_iris_are_byte_identical_to_the_legacy_literals() {
        let root = domain_root_node(SLUG, "Infrastructure");
        assert_eq!(
            root.owl_class_iri.as_deref(),
            Some(format!("urn:ngm:domain:{}", SLUG).as_str())
        );
        assert_eq!(
            root.owl_class_iri.as_deref(),
            Some("urn:ngm:domain:infrastructure")
        );
        let e = loaded(10, 11, "has-part");
        assert_eq!(e.id, "urn:ngm:edge:10:11:domain_10_11");
        assert_eq!(
            crate::uri::ngm::parse_edge_iri(&e.id).map(|r| (r.source, r.target, r.edge_id)),
            Some((10, 11, "domain_10_11".to_string()))
        );
    }

    fn assert_invariant(g: &GraphData, members: &[u32]) {
        let root = domain_root_node_id(SLUG);
        let roots: Vec<u32> = g
            .nodes
            .iter()
            .filter(|n| is_domain_root(n))
            .map(|n| n.id)
            .collect();
        assert_eq!(roots, vec![root], "one root, at the derived id");
        let mut spokes: Vec<u32> = g
            .edges
            .iter()
            .filter(|e| roots.contains(&e.source) || roots.contains(&e.target))
            .inspect(|e| {
                assert_eq!(e.source, root);
                assert_eq!(e.edge_type.as_deref(), Some(DOMAIN_MEMBER_EDGE_TYPE));
            })
            .map(|e| e.target)
            .collect();
        spokes.sort_unstable();
        assert_eq!(spokes, members, "one domain_member spoke per member");
    }

    fn graph(nodes: Vec<Node>, edges: Vec<Edge>) -> GraphData {
        let mut g = GraphData::new();
        g.nodes = nodes;
        g.edges = edges;
        g
    }

    #[test]
    fn a_fresh_graph_gets_one_root_and_its_spokes() {
        let g = graph(vec![page(10), page(11)], vec![]);
        let plan = plan_domain_roots(&g, true);
        assert_eq!(plan.live_roots, 1);
        assert_invariant(&apply(g, &plan), &[10, 11]);
    }

    #[test]
    fn a_reconciled_graph_plans_nothing() {
        let g = graph(vec![page(10), page(11)], vec![]);
        let g = apply(g.clone(), &plan_domain_roots(&g, true));
        assert!(
            plan_domain_roots(&g, true).is_noop(),
            "a second sync writes nothing"
        );
    }

    #[test]
    fn two_counter_minted_roots_with_both_labels_collapse_to_one() {
        // The live store on 2 Oct: root 937 from an old process with
        // `hierarchical` spokes; root 1 from the next with `domain_member`
        // spokes, one of them to root 937 (a root counted as a member).
        let edges = vec![
            loaded(937, 10, "hierarchical"),
            loaded(937, 11, "hierarchical"),
            loaded(1, 10, DOMAIN_MEMBER_EDGE_TYPE),
            loaded(1, 11, DOMAIN_MEMBER_EDGE_TYPE),
            loaded(1, 937, DOMAIN_MEMBER_EDGE_TYPE),
        ];
        let g = graph(
            vec![page(10), page(11), legacy_root(937), legacy_root(1)],
            edges,
        );
        let plan = plan_domain_roots(&g, true);
        assert_eq!(plan.edges_to_remove.len(), 5);
        let mut purged = plan.nodes_to_remove.clone();
        purged.sort_unstable();
        assert_eq!(purged, vec![1, 937]);
        assert_invariant(&apply(g, &plan), &[10, 11]);
    }

    #[test]
    fn a_hierarchical_spoke_on_the_live_root_is_relabelled() {
        let root = domain_root_node_id(SLUG);
        let mut r = domain_root_node(SLUG, "Infrastructure");
        r.node_type = None; // as loaded: node_type does not round-trip
        let g = graph(
            vec![page(10), page(11), r],
            vec![
                loaded(root, 10, "hierarchical"),
                loaded(root, 11, DOMAIN_MEMBER_EDGE_TYPE),
            ],
        );
        let plan = plan_domain_roots(&g, true);
        assert!(
            plan.roots_to_write.is_empty(),
            "an unchanged root is not rewritten"
        );
        assert_invariant(&apply(g, &plan), &[10, 11]);
    }

    #[test]
    fn a_spoke_sharing_its_iri_with_a_removed_copy_is_written_again() {
        // An insert over an existing IRI appends triples, so one IRI can load
        // as two edges. Removing the bad copy by IRI removes the good one too.
        let root = domain_root_node_id(SLUG);
        let good = loaded(root, 10, DOMAIN_MEMBER_EDGE_TYPE);
        let mut bad = good.clone();
        bad.edge_type = Some("hierarchical".to_string());
        let g = graph(
            vec![page(10), domain_root_node(SLUG, "Infrastructure")],
            vec![good, bad],
        );
        let plan = plan_domain_roots(&g, true);
        assert_eq!(plan.edges_to_add.len(), 1, "the kept copy is re-added");
        assert_invariant(&apply(g, &plan), &[10]);
    }

    #[test]
    fn spokes_to_former_members_go_and_unrelated_root_edges_stay() {
        let root = domain_root_node_id(SLUG);
        let mut moved = page(12);
        moved.group = Some("robotics-but-unknown".to_string());
        let mut typed = loaded(root, 99, "structural");
        typed.owl_property_iri = Some("urn:example:p".to_string());
        let g = graph(
            vec![page(10), moved, domain_root_node(SLUG, "Infrastructure")],
            vec![
                loaded(root, 10, DOMAIN_MEMBER_EDGE_TYPE),
                loaded(root, 12, DOMAIN_MEMBER_EDGE_TYPE),
                typed.clone(),
            ],
        );
        let plan = plan_domain_roots(&g, true);
        assert_eq!(
            plan.edges_to_remove,
            vec![loaded(root, 12, DOMAIN_MEMBER_EDGE_TYPE).id]
        );
        assert!(
            !plan.edges_to_remove.contains(&typed.id),
            "an edge with provenance is not a spoke"
        );
    }

    #[test]
    fn an_emptied_domain_loses_its_root() {
        let root = domain_root_node_id(SLUG);
        let g = graph(vec![domain_root_node(SLUG, "Infrastructure")], vec![]);
        let plan = plan_domain_roots(&g, true);
        assert_eq!(plan.live_roots, 0);
        assert_eq!(plan.nodes_to_remove, vec![root]);
    }

    #[test]
    fn the_root_id_is_a_pure_function_of_the_slug() {
        assert_eq!(domain_root_node_id(SLUG), domain_root_node_id(SLUG));
        assert_ne!(domain_root_node_id(SLUG), domain_root_node_id("robotics"));
        assert_ne!(domain_root_node_id(SLUG), 0);
    }
}

/// The stored links after one, two and three syncs, against a real store.
#[cfg(test)]
mod inferred_link_convergence_tests {
    use super::*;
    use crate::adapters::{OxigraphGraphRepository, OxigraphOntologyRepository};
    use visionclaw_domain::models::edge::{Edge, EdgeProvenance};

    fn closure(parents: std::ops::Range<u32>) -> Vec<OwlAxiom> {
        parents
            .map(|p| OwlAxiom {
                id: None,
                axiom_type: AxiomType::SubClassOf,
                subject: "c:1".into(),
                object: format!("c:{p}"),
                annotations: Default::default(),
            })
            .collect()
    }

    async fn sync(repo: &dyn KnowledgeGraphRepository, axioms: &[OwlAxiom], complete: bool) {
        let graph = repo.load_graph().await.unwrap();
        let resolve = |iri: &str| iri.strip_prefix("c:").and_then(|n| n.parse().ok());
        let done =
            write_inferred_links(repo, &graph, axioms, axioms, &resolve, &|_| true, complete).await;
        assert!(done.errors.is_empty(), "{:?}", done.errors);
    }

    /// `(inferred targets, asserted edges)` of the store.
    async fn stored(repo: &dyn KnowledgeGraphRepository) -> (Vec<u32>, Vec<(u32, u32)>) {
        let graph = repo.load_graph().await.unwrap();
        let (mut inferred, mut asserted) = (Vec::new(), Vec::new());
        for edge in &graph.edges {
            if edge.provenance == Some(EdgeProvenance::Inferred) {
                inferred.push(edge.target);
            } else {
                asserted.push((edge.source, edge.target));
            }
        }
        inferred.sort_unstable();
        inferred.dedup();
        asserted.sort_unstable();
        asserted.dedup();
        (inferred, asserted)
    }

    #[tokio::test]
    async fn inferred_links_are_stable_from_the_first_sync_on() {
        let dir = tempfile::tempdir().unwrap();
        let onto = OxigraphOntologyRepository::open(dir.path()).await.unwrap();
        let repo = OxigraphGraphRepository::from_store(onto.store().clone());
        let asserted = |id: &str, target: u32| {
            let mut edge = Edge::new(1, target, 1.0).with_provenance(EdgeProvenance::Asserted);
            if !id.is_empty() {
                edge.id = id.into();
            }
            edge
        };
        // One asserted link of its own, and one stored under the subject an
        // inferred link has, which then carries both.
        repo.batch_add_edges(vec![
            asserted("1_50_is-a", 50),
            super::mat::build_inferred_edge(1, 60),
            asserted("", 60),
        ])
        .await
        .unwrap();
        let kept = vec![(1, 50), (1, 60)];
        let first: Vec<u32> = (10..18).collect();

        for round in 1..=3 {
            sync(&repo, &closure(10..40), true).await;
            let (inferred, asserted) = stored(&repo).await;
            let inferred: Vec<u32> = inferred.into_iter().filter(|t| *t != 60).collect();
            assert_eq!(inferred, first, "sync {round}");
            assert_eq!(asserted, kept, "sync {round}");
        }

        // Nothing goes after an incomplete listing, or without a closure.
        sync(&repo, &closure(20..22), false).await;
        assert!(stored(&repo).await.0.contains(&10));
        sync(&repo, &[], true).await;
        assert!(stored(&repo).await.0.contains(&10));

        // Two complete syncs with another closure: the old links go.
        for round in 1..=2 {
            sync(&repo, &closure(20..22), true).await;
            let (inferred, asserted) = stored(&repo).await;
            // 60 stays under its asserted subject.
            assert_eq!(inferred, vec![20, 21, 60], "sync {round}");
            assert_eq!(asserted, kept, "sync {round}");
        }
    }
}

/// What a reader of the public pages sees of the inferred links is what the
/// sync would select in a store that never held the hidden pages.
#[cfg(test)]
mod hidden_pages_and_inferred_links_tests {
    use super::*;
    use std::collections::{BTreeSet, HashSet};

    /// The transitive closure of `edges`, standing for the reasoner.
    fn closure(edges: &[(u32, u32)]) -> Vec<OwlAxiom> {
        let mut pairs: BTreeSet<(u32, u32)> = edges.iter().copied().collect();
        loop {
            let more: Vec<(u32, u32)> = pairs
                .iter()
                .flat_map(|&(a, b)| {
                    let next = pairs.iter().filter(move |&&(c, _)| c == b);
                    next.map(move |&(_, d)| (a, d))
                })
                .filter(|pair| !pairs.contains(pair))
                .collect();
            if more.is_empty() {
                break;
            }
            pairs.extend(more);
        }
        pairs
            .into_iter()
            .map(|(a, b)| OwlAxiom {
                id: None,
                axiom_type: AxiomType::SubClassOf,
                subject: format!("c:{a}"),
                object: format!("c:{b}"),
                annotations: Default::default(),
            })
            .collect()
    }

    fn shown(
        full: &[(u32, u32)],
        view: &[(u32, u32)],
        public: &dyn Fn(u32) -> bool,
    ) -> Vec<(u32, u32)> {
        let resolve = |iri: &str| iri.strip_prefix("c:").and_then(|n| n.parse().ok());
        let selection = GitHubSyncService::select_inferred_edges_for_sync(
            &closure(full),
            &closure(view),
            &resolve,
            &HashSet::new(),
            public,
        );
        let mut pairs: Vec<(u32, u32)> = selection
            .edges
            .iter()
            .map(|e| (e.source, e.target))
            .filter(|&(c, p)| public(c) && public(p))
            .collect();
        pairs.sort_unstable();
        pairs
    }

    #[test]
    fn hidden_pages_neither_remove_nor_add_a_public_link() {
        use rand::{rngs::StdRng, Rng, SeedableRng};
        for seed in 0..300u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let public: HashSet<u32> = (1..=16).filter(|_| rng.gen_bool(0.6)).collect();
            let is_public = |id: u32| public.contains(&id);
            let edges: Vec<(u32, u32)> = (0..28)
                .map(|_| (rng.gen_range(1..=15), rng.gen_range(2..=16)))
                .filter(|(a, b)| a < b)
                .collect();
            let without: Vec<(u32, u32)> = edges
                .iter()
                .copied()
                .filter(|&(a, b)| is_public(a) && is_public(b))
                .collect();
            assert_eq!(
                shown(&edges, &without, &is_public),
                shown(&without, &without, &|id| is_public(id)),
                "seed {seed}"
            );
        }
    }
}

#[cfg(test)]
mod adr_2071_inferred_edge_tests {
    //! ADR-2071 acceptance evidence — the post-sync Whelk path uses the shared
    //! `inferred_edge_materialiser` selection rules (the never-called
    //! `OntologyPipelineService` copy was deleted by ADR-2192).
    //!
    //! [`legacy_select_inferred_edges`] is a verbatim reference copy of the
    //! hand-rolled loop this change deleted from `run_post_sync_reasoning`. It
    //! exists ONLY here, so the behavioural delta the ADR promises is asserted
    //! rather than argued: same fixtures through both, differing edge sets.

    use super::*;
    use crate::services::inferred_edge_materialiser::edge_is_inferred;
    use std::collections::{HashMap, HashSet};

    fn axiom(subject: &str, object: &str) -> OwlAxiom {
        OwlAxiom {
            id: None,
            axiom_type: AxiomType::SubClassOf,
            subject: subject.to_string(),
            object: object.to_string(),
            annotations: HashMap::new(),
        }
    }

    /// Identity resolver over a fixed IRI→node-id table.
    fn table_resolver(pairs: &[(&'static str, u32)]) -> impl Fn(&str) -> Option<u32> {
        let map: HashMap<String, u32> = pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        move |iri: &str| map.get(iri).copied()
    }

    /// REFERENCE COPY of the superseded hand-rolled selection (deleted from
    /// production by ADR-2071). No transitive reduction, no asserted-pair
    /// suppression, no per-child cap, `inferred` edge-type, no `inferred`
    /// metadata key. Kept only to pin the delta.
    fn legacy_select_inferred_edges(
        axioms: &[OwlAxiom],
        resolve: &dyn Fn(&str) -> Option<u32>,
    ) -> Vec<Edge> {
        let mut inferred_edges = Vec::new();
        for axiom in axioms {
            if axiom.axiom_type == AxiomType::SubClassOf
                && !axiom.subject.contains("owl#Nothing")
                && !axiom.object.contains("owl#Thing")
                && axiom.subject != axiom.object
            {
                if let (Some(src_id), Some(tgt_id)) =
                    (resolve(&axiom.subject), resolve(&axiom.object))
                {
                    let mut edge_meta = HashMap::new();
                    edge_meta.insert("source_iri".to_string(), axiom.subject.clone());
                    edge_meta.insert("target_iri".to_string(), axiom.object.clone());
                    edge_meta.insert("axiom_type".to_string(), "SubClassOf".to_string());
                    inferred_edges.push(Edge {
                        id: format!("inferred_{}_{}", src_id, tgt_id),
                        source: src_id,
                        target: tgt_id,
                        weight: 0.4,
                        edge_type: Some("inferred".to_string()),
                        owl_property_iri: None,
                        metadata: Some(edge_meta),
                        provenance: None,
                    });
                }
            }
        }
        inferred_edges
    }

    fn pairs_of(edges: &[Edge]) -> Vec<(u32, u32)> {
        let mut v: Vec<(u32, u32)> = edges.iter().map(|e| (e.source, e.target)).collect();
        v.sort_unstable();
        v
    }

    /// A three-level chain A ⊑ B ⊑ C as Whelk emits it: the TRANSITIVE closure,
    /// so A→C is present in the axiom set. Node ids: A=1, B=2, C=3.
    fn chain_fixture() -> Vec<OwlAxiom> {
        vec![
            axiom("urn:c:A", "urn:c:B"),
            axiom("urn:c:A", "urn:c:C"), // long-range grandparent entailment
            axiom("urn:c:B", "urn:c:C"),
        ]
    }

    const CHAIN_NODES: &[(&str, u32)] = &[("urn:c:A", 1), ("urn:c:B", 2), ("urn:c:C", 3)];

    #[test]
    fn three_level_hierarchy_drops_the_long_range_grandparent_edge() {
        // ADR-2071 acceptance test 1: A→B and B→C survive; A→C does not.
        let resolve = table_resolver(CHAIN_NODES);
        let sel = GitHubSyncService::select_inferred_edges_for_sync(
            &chain_fixture(),
            &chain_fixture(),
            &resolve,
            &HashSet::new(),
            &|_| true,
        );
        assert_eq!(
            pairs_of(&sel.edges),
            vec![(1, 2), (2, 3)],
            "immediate parents only — no A→C long-range edge"
        );
        assert_eq!(sel.considered_axioms, 3, "all three axioms are non-vacuous");
        assert_eq!(
            sel.immediate_pairs, 2,
            "transitive reduction keeps two pairs"
        );
        assert_eq!(sel.unresolved_endpoints, 0);
    }

    #[test]
    fn legacy_loop_emitted_the_long_range_edge_the_shared_path_suppresses() {
        // The recorded delta: the superseded loop emits 3 edges for the same
        // fixture, the shared path 2. This is the ADR's "edge counts will drop".
        let resolve = table_resolver(CHAIN_NODES);
        let legacy = legacy_select_inferred_edges(&chain_fixture(), &resolve);
        let shared = GitHubSyncService::select_inferred_edges_for_sync(
            &chain_fixture(),
            &chain_fixture(),
            &resolve,
            &HashSet::new(),
            &|_| true,
        );
        assert_eq!(pairs_of(&legacy), vec![(1, 2), (1, 3), (2, 3)]);
        assert_eq!(pairs_of(&shared.edges), vec![(1, 2), (2, 3)]);

        // Every dropped pair is a transitive ancestor of a retained one
        // (acceptance criterion 2): (1,3) is reachable 1→2→3.
        let retained: HashSet<(u32, u32)> = pairs_of(&shared.edges).into_iter().collect();
        for dropped in pairs_of(&legacy)
            .into_iter()
            .filter(|p| !retained.contains(p))
        {
            assert!(
                retained.iter().any(|&(c, m)| c == dropped.0
                    && retained.iter().any(|&(c2, p2)| c2 == m && p2 == dropped.1)),
                "dropped {:?} is not a transitive ancestor of a retained edge",
                dropped
            );
        }
    }

    #[test]
    fn asserted_pairs_are_suppressed_on_the_sync_path() {
        // The legacy loop had no asserted diff and would duplicate the asserted
        // 1—2 hierarchy edge; the shared path suppresses it in both directions.
        let resolve = table_resolver(CHAIN_NODES);
        let asserted: HashSet<(u32, u32)> = [(2, 1), (1, 2)].into_iter().collect();
        let legacy = legacy_select_inferred_edges(&chain_fixture(), &resolve);
        assert!(pairs_of(&legacy).contains(&(1, 2)), "legacy duplicated it");

        let shared = GitHubSyncService::select_inferred_edges_for_sync(
            &chain_fixture(),
            &chain_fixture(),
            &resolve,
            &asserted,
            &|_| true,
        );
        assert_eq!(
            pairs_of(&shared.edges),
            vec![(2, 3)],
            "asserted 1—2 suppressed either direction"
        );
    }

    #[test]
    fn per_child_cap_applies_to_the_sync_path() {
        // A child with more immediate inferred parents than the cap. Ten sibling
        // parents, none an ancestor of another, so the reduction keeps all ten and
        // only the cap can bound them.
        let mut axioms = Vec::new();
        let mut table: Vec<(&'static str, u32)> = vec![("urn:c:kid", 1)];
        const PARENTS: &[&str] = &[
            "urn:c:p0", "urn:c:p1", "urn:c:p2", "urn:c:p3", "urn:c:p4", "urn:c:p5", "urn:c:p6",
            "urn:c:p7", "urn:c:p8", "urn:c:p9",
        ];
        for (i, p) in PARENTS.iter().enumerate() {
            axioms.push(axiom("urn:c:kid", p));
            table.push((p, 100 + i as u32));
        }
        let resolve = table_resolver(&table);

        let legacy = legacy_select_inferred_edges(&axioms, &resolve);
        assert_eq!(legacy.len(), 10, "legacy path had no cap");

        let shared = GitHubSyncService::select_inferred_edges_for_sync(
            &axioms,
            &axioms,
            &resolve,
            &HashSet::new(),
            &|_| true,
        );
        assert_eq!(
            shared.edges.len(),
            crate::services::inferred_edge_materialiser::DEFAULT_MAX_INFERRED_PARENTS_PER_CHILD,
            "capped at 8 inferred parents per child"
        );
    }

    #[test]
    fn emitted_edges_carry_the_inferred_flag_the_client_reads() {
        // The behavioural bug ADR-2071 fixes: the legacy edges set edge_type
        // "inferred" but NOT metadata["inferred"], so `edge_is_inferred` — the
        // predicate the broadcast path and the XR shader use — returned false and
        // sync-produced edges never rendered on the inferred channel.
        let resolve = table_resolver(CHAIN_NODES);
        let legacy = legacy_select_inferred_edges(&chain_fixture(), &resolve);
        assert!(
            legacy.iter().all(|e| !edge_is_inferred(e)),
            "legacy edges were invisible to edge_is_inferred"
        );

        let shared = GitHubSyncService::select_inferred_edges_for_sync(
            &chain_fixture(),
            &chain_fixture(),
            &resolve,
            &HashSet::new(),
            &|_| true,
        );
        assert!(
            shared.edges.iter().all(edge_is_inferred),
            "every shared-path edge classifies as inferred"
        );
        for e in &shared.edges {
            assert_eq!(e.edge_type.as_deref(), Some("hierarchical"));
            let meta = e.metadata.as_ref().expect("provenance metadata retained");
            assert_eq!(
                meta.get("axiom_type").map(String::as_str),
                Some("SubClassOf")
            );
            assert!(meta.contains_key("source_iri") && meta.contains_key("target_iri"));
        }
    }

    #[test]
    fn vacuous_axioms_and_unresolved_endpoints_are_accounted_for() {
        let axioms = vec![
            axiom("urn:c:A", "http://www.w3.org/2002/07/owl#Thing"), // vacuous: top parent
            axiom("http://www.w3.org/2002/07/owl#Nothing", "urn:c:A"), // vacuous: bottom child
            axiom("urn:c:A", "urn:c:A"),                             // vacuous: self
            axiom("urn:c:A", "urn:c:B"),                             // real
            axiom("urn:c:A", "urn:c:missing"),                       // unresolvable parent
        ];
        let resolve = table_resolver(CHAIN_NODES);
        let sel = GitHubSyncService::select_inferred_edges_for_sync(
            &axioms,
            &axioms,
            &resolve,
            &HashSet::new(),
            &|_| true,
        );
        assert_eq!(
            sel.considered_axioms, 2,
            "three vacuous axioms filtered out"
        );
        assert_eq!(
            sel.immediate_pairs, 2,
            "A→B and A→missing survive reduction"
        );
        assert_eq!(sel.unresolved_endpoints, 1, "urn:c:missing counted");
        assert_eq!(pairs_of(&sel.edges), vec![(1, 2)]);
    }

    #[test]
    fn selection_is_deterministic_regardless_of_axiom_order() {
        let resolve = table_resolver(CHAIN_NODES);
        let mut reversed = chain_fixture();
        reversed.reverse();
        let a = GitHubSyncService::select_inferred_edges_for_sync(
            &chain_fixture(),
            &chain_fixture(),
            &resolve,
            &HashSet::new(),
            &|_| true,
        );
        let b = GitHubSyncService::select_inferred_edges_for_sync(
            &reversed,
            &reversed,
            &resolve,
            &HashSet::new(),
            &|_| true,
        );
        assert_eq!(pairs_of(&a.edges), pairs_of(&b.edges));
    }

    /// ADR-2071 acceptance evidence — REAL reasoner output, not a hand-written
    /// axiom list. Loads a corpus-shaped class hierarchy (a 6-level chain, a
    /// diamond and a multi-parent leaf) into the production
    /// [`WhelkInferenceEngine`], then runs the entailed axioms through BOTH the
    /// superseded hand-rolled loop and the shared module, reporting the edge-count
    /// delta the ADR requires. Stands in for the live Oxigraph shadow sync, which
    /// is not reachable from the build container.
    #[tokio::test]
    async fn shadow_comparison_over_real_whelk_output() {
        use visionclaw_domain::ports::ontology_repository::OwlClass;

        // A ⊑ B ⊑ C ⊑ D ⊑ E ⊑ F (6-level chain), plus a diamond
        // X ⊑ {Y,Z} ⊑ W, plus a leaf with three unrelated parents.
        let chain = ["A", "B", "C", "D", "E", "F"];
        let iri = |n: &str| format!("http://example.org/adr2071#{}", n);

        let mut classes: Vec<OwlClass> = Vec::new();
        let mut axioms: Vec<OwlAxiom> = Vec::new();
        let sub = |child: &str, parent: &str, axioms: &mut Vec<OwlAxiom>| {
            axioms.push(OwlAxiom {
                id: None,
                axiom_type: AxiomType::SubClassOf,
                subject: iri(child),
                object: iri(parent),
                annotations: std::collections::HashMap::new(),
            });
        };
        for name in chain
            .iter()
            .chain(["W", "X", "Y", "Z", "L", "P1", "P2", "P3"].iter())
        {
            classes.push(OwlClass {
                iri: iri(name),
                label: Some((*name).to_string()),
                ..Default::default()
            });
        }
        for w in chain.windows(2) {
            sub(w[0], w[1], &mut axioms);
        }
        sub("X", "Y", &mut axioms);
        sub("X", "Z", &mut axioms);
        sub("Y", "W", &mut axioms);
        sub("Z", "W", &mut axioms);
        for p in ["P1", "P2", "P3"] {
            sub("L", p, &mut axioms);
        }
        let asserted_axiom_count = axioms.len();

        let mut engine = WhelkInferenceEngine::new();
        engine
            .load_ontology(classes, axioms)
            .await
            .expect("whelk load_ontology");
        let results = engine.infer().await.expect("whelk infer");

        // Node ids mirror the IRI order; the resolver is exact-IRI.
        let table: std::collections::HashMap<String, u32> = chain
            .iter()
            .chain(["W", "X", "Y", "Z", "L", "P1", "P2", "P3"].iter())
            .enumerate()
            .map(|(i, n)| (iri(n), i as u32 + 1))
            .collect();
        let resolve = move |i: &str| table.get(i).copied();

        let legacy = legacy_select_inferred_edges(&results.inferred_axioms, &resolve);
        let shared = GitHubSyncService::select_inferred_edges_for_sync(
            &results.inferred_axioms,
            &results.inferred_axioms,
            &resolve,
            &HashSet::new(),
            &|_| true,
        );

        let legacy_pairs = pairs_of(&legacy);
        let shared_pairs = pairs_of(&shared.edges);
        // Printed with `--nocapture`; these are the counts recorded in the ADR.
        println!(
            "ADR-2071 shadow comparison: {} asserted axioms → {} Whelk entailments → \
             legacy {} edges, shared {} edges (delta {})",
            asserted_axiom_count,
            results.inferred_axioms.len(),
            legacy_pairs.len(),
            shared_pairs.len(),
            legacy_pairs.len() as i64 - shared_pairs.len() as i64
        );

        assert!(
            shared_pairs.len() <= legacy_pairs.len(),
            "the shared path never emits MORE edges than the legacy loop"
        );
        // Retained set is a subset of what the legacy loop emitted: this change
        // only ever removes edges, it never invents new ones.
        let legacy_set: HashSet<(u32, u32)> = legacy_pairs.iter().copied().collect();
        for p in &shared_pairs {
            assert!(
                legacy_set.contains(p),
                "retained {:?} is new — not allowed",
                p
            );
        }
        // Per-child cap holds over real reasoner output.
        let mut per_child: HashMap<u32, usize> = HashMap::new();
        for (c, _) in &shared_pairs {
            *per_child.entry(*c).or_insert(0) += 1;
        }
        assert!(
            per_child.values().all(|&n| n
                <= crate::services::inferred_edge_materialiser::DEFAULT_MAX_INFERRED_PARENTS_PER_CHILD),
            "per-child cap holds on real reasoner output"
        );
        // Every retained edge classifies as inferred for the client channel.
        assert!(shared.edges.iter().all(edge_is_inferred));
    }
}

/// PRD-sovereign-corpus Q16: the governed ontology bundle is
/// `type: Class|Property|Individual` in `knowledge/` **only**, while the KG
/// graph ingest keeps both base paths.
#[cfg(test)]
mod sovereign_corpus_scope_tests {
    use super::*;

    /// A changed rule under an unchanged name would leave stored nodes with the
    /// old answer. When this fails, change `PUBLICATION_RULE` and both values.
    #[test]
    fn the_publication_rule_name_changes_with_the_rule() {
        use sha2::{Digest, Sha256};
        let rows: Vec<serde_json::Value> = serde_json::from_str(include_str!(
            "../../crates/vault-core/tests/fixtures/ontomark-visibility/generated.json"
        ))
        .unwrap();
        // A bare scheme is no class marker (2026-12-28). The name stays: a new
        // one reads every page again, which is the owner's to order.
        let bare_scheme = serde_json::json!({
            "path": "knowledge/Bare.md",
            "text": "---\nowl-class: \"https://\"\n---\n",
        });
        let vocabulary = Vocabulary::from_yaml_str("version: 3\n").unwrap();
        let mut answers = Sha256::new();
        for row in rows.iter().chain([&bare_scheme]) {
            let (path, text) = (row["path"].as_str().unwrap(), row["text"].as_str().unwrap());
            for vocabulary in [Some(&vocabulary), None] {
                let rules = visionclaw_domain::vault::Rules::for_path(path, vocabulary);
                let meta = visionclaw_domain::vault::parse(text, rules);
                answers.update([u8::from(meta.public), u8::from(meta.is_kg_included())]);
            }
        }
        let answers = format!("{:x}", answers.finalize());
        assert_eq!(
            (PUBLICATION_RULE, &answers[..16]),
            ("2026-12-24.2", "c69b5ea943904706")
        );
    }

    /// The ontology type the ingest seam reports for a page, if any.
    fn declared_ontology_type(path: &str, content: &str) -> Option<String> {
        let bases = vec!["knowledge".to_string(), "working".to_string()];
        parse_page(content, path, &bases)
            .expect("fixture frontmatter parses")
            .map(|parsed| parsed.ontology_type)
    }

    #[test]
    fn only_a_node_with_a_token_nobody_knows_is_forgotten() {
        let node = |id: u32, token: Option<&str>| {
            let mut node = visionclaw_domain::models::node::Node {
                id,
                ..Default::default()
            };
            let token = token.map(|t| (FILE_TOKEN_KEY.to_string(), t.to_string()));
            node.metadata.extend(token);
            node
        };
        let nodes = [
            node(1, None),
            node(2, Some("known")),
            node(3, Some("lost")),
            node(4, Some("lost too")),
            node(5, Some("known")),
        ];
        let known = ["known"].into();
        let found = Forgotten::among(&nodes, &known, &[1, 2, 4].into());
        assert_eq!((found.gone, found.claimed), (vec![3], 2));
        // An empty database over a graph from before the tokens.
        let old = [node(1, None), node(2, None)];
        let found = Forgotten::among(&old, &Default::default(), &Default::default());
        assert_eq!(found, Forgotten::default());
    }

    #[test]
    fn only_knowledge_paths_are_knowledge() {
        assert!(is_knowledge_path("knowledge/A.md"));
        assert!(is_knowledge_path("./knowledge/A.md"));
        assert!(is_knowledge_path("/knowledge/A.md"));
        assert!(!is_knowledge_path("working/A.md"));
        assert!(!is_knowledge_path("working/knowledge/A.md"));
    }

    #[test]
    fn a_working_twin_yields_to_its_knowledge_page_and_nothing_else_does() {
        let index = visionclaw_domain::vault::VaultIndex::from_identities(["Camera"]);
        let bases = vec!["knowledge".to_string(), "working".to_string()];
        let parser = KnowledgeGraphParser::new();
        let camera = parser.page_name_to_id("Camera");
        let knowledge_ids: std::collections::HashSet<u32> = [camera].into_iter().collect();
        let scope = SyncScope {
            file_tokens: &Default::default(),
            known_tokens: &Default::default(),
            before: &Default::default(),
            contested: &Default::default(),
            vault: visionclaw_domain::vault::VaultContext::new(&index, &bases),
            knowledge_ids: &knowledge_ids,
            vocabulary: None,
            jev: None,
            history: &crate::services::corpus_source::HistoryMap::new(),
            roster: None,
            read: &std::sync::Mutex::default(),
            judged: &std::sync::Mutex::default(),
        };
        assert!(scope.yields_to_knowledge("working/Camera.md", camera));
        assert!(
            !scope.yields_to_knowledge("knowledge/Camera.md", camera),
            "the knowledge page itself never yields"
        );
        assert!(
            !scope.yields_to_knowledge("working/Lens.md", parser.page_name_to_id("Lens")),
            "a working page with no knowledge twin is authored in its own right"
        );
    }

    /// ontomark's publication table through the sync's gate and the node it
    /// builds: the node carries the public flag exactly when ontomark
    /// publishes the page, with or without an `owl-class` (which admits a page
    /// to the graph and never publishes it).
    #[test]
    fn a_node_is_public_exactly_when_ontomarks_table_publishes_its_page() {
        let table: serde_json::Value = serde_json::from_str(include_str!(
            "../../crates/vault-core/tests/fixtures/ontomark-visibility/cases.json"
        ))
        .unwrap();
        let cases = table["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 38);
        let vocabulary = Vocabulary::from_yaml_str("version: 3\n").unwrap();
        let mut wrong = Vec::new();
        for (i, case) in cases.iter().enumerate() {
            let text = |k: &str| case[k].as_str().unwrap();
            let public = case["public"].as_bool().unwrap();
            let repo_path = format!("{}/{}", text("vault"), text("path"));
            let rules = visionclaw_domain::vault::Rules::for_path(&repo_path, Some(&vocabulary));
            for class in ["", "owl-class: mv:Thing\n"] {
                let page = format!("---\ntype: Note\n{class}{}---\nBody.\n", text("fields"));
                assert_eq!(
                    page_is_kg_included(&page, rules),
                    public || !class.is_empty(),
                    "case {} {class}",
                    i + 1
                );
                let graph =
                    KnowledgeGraphParser::new().parse_with_index(&page, text("path"), None, rules);
                let shown = visionclaw_domain::utils::visibility_filter::node_is_visible(
                    &graph.nodes[0],
                    None,
                );
                if shown != public {
                    wrong.push(format!("case {} {class:?}: {}", i + 1, text("why")));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// A public `working/` Episode — exactly the 188 field-notes pages
    /// PRD-sovereign-corpus Q16 relocates out of `knowledge/`.
    fn working_episode_page() -> &'static str {
        "---\ntype: Episode\npublic: true\ntitle: Invented Episode\nsource: The Podcast\nepisode-date: 2026-08-01\ntier: '2'\n---\n\n# Invented Episode\n\nEvidence body.\n"
    }

    fn knowledge_class_page() -> &'static str {
        "---\ntype: Class\nresource: urn:ngm:class:camera\nstatus: stable\npublic: true\ntitle: Camera\n---\n\n# Camera\n"
    }

    #[test]
    fn a_public_working_episode_is_a_graph_node_but_never_an_ontology_class() {
        let episode = working_episode_page();

        // It IS admitted to the knowledge graph: `public: true` opens the §V4
        // gate, and the graph ingest keeps BOTH base paths.
        assert!(
            page_is_kg_included(episode, visionclaw_domain::vault::Rules::PublicFlag),
            "a public working page is still a graph node"
        );

        // It is NOT part of the ontology bundle — it declares no ontology type,
        // so nothing stamps it and the assert-graph rebuild cannot see it.
        assert_eq!(
            declared_ontology_type("working/field-notes/invented-episode.md", episode),
            None,
            "an Episode is not a Class, Property or Individual"
        );

        // …and the same page is still not ontology if it were misfiled under
        // knowledge/: the `type` is the declaration, not the directory.
        assert_eq!(
            declared_ontology_type("knowledge/invented-episode.md", episode),
            None
        );
    }

    #[test]
    fn only_a_knowledge_page_with_an_ontology_type_joins_the_bundle() {
        let class_page = knowledge_class_page();
        assert_eq!(
            declared_ontology_type("knowledge/Camera.md", class_page),
            Some("Class".to_string())
        );
        // Leading `./` and `/` are normalised — the corpus source emits both.
        assert_eq!(
            declared_ontology_type("./knowledge/Camera.md", class_page),
            Some("Class".to_string())
        );

        // Property and Individual qualify too (vocabulary.yaml `types:`).
        for t in ["Property", "Individual"] {
            let page =
                format!("---\ntype: {t}\nresource: urn:ngm:class:x\nstatus: draft\n---\n\n# X\n");
            assert_eq!(
                declared_ontology_type("knowledge/X.md", &page),
                Some(t.to_string())
            );
        }

        // The SAME class page under working/ does not: Q16 scopes the governed
        // bundle to knowledge/ only, so a working-vault draft cannot smuggle a
        // class into Whelk.
        assert_eq!(
            declared_ontology_type("working/Camera.md", class_page),
            None
        );

        // A knowledge page with no `type` at all is graph-only.
        assert_eq!(
            declared_ontology_type("knowledge/Plain.md", "---\npublic: true\n---\n\n# Plain\n"),
            None
        );
    }
}

/// The ontology-agent routes read the closure the sync computes: one shared
/// engine, populated by [`GitHubSyncService::reason_into_shared`] at startup
/// and after every sync.
#[cfg(test)]
mod shared_inference_tests {
    use super::*;
    use std::collections::HashMap;
    use visionclaw_domain::ports::ontology_repository::OwlClass;

    fn class(iri: &str) -> OwlClass {
        OwlClass {
            iri: iri.to_string(),
            label: Some(iri.to_string()),
            ..Default::default()
        }
    }

    fn sub(a: &str, b: &str) -> OwlAxiom {
        OwlAxiom {
            id: None,
            axiom_type: AxiomType::SubClassOf,
            subject: a.to_string(),
            object: b.to_string(),
            annotations: HashMap::new(),
        }
    }

    /// An in-memory Oxigraph store holding `A ⊑ B ⊑ C`, asserted only.
    async fn chain_repo() -> OxigraphOntologyRepository {
        let store = oxigraph::store::Store::new().expect("in-memory store");
        let repo = OxigraphOntologyRepository::from_store(Arc::new(store));
        for iri in ["urn:t:A", "urn:t:B", "urn:t:C"] {
            repo.add_owl_class(&class(iri)).await.expect("add class");
        }
        repo.add_axiom(&sub("urn:t:A", "urn:t:B"))
            .await
            .expect("axiom");
        repo.add_axiom(&sub("urn:t:B", "urn:t:C"))
            .await
            .expect("axiom");
        repo
    }

    #[tokio::test]
    async fn reasoning_populates_the_shared_engine_the_routes_hold() {
        let repo = chain_repo().await;
        let shared = Arc::new(RwLock::new(WhelkInferenceEngine::new()));
        let routes_handle = shared.clone();
        assert!(!routes_handle.read().await.has_closure());

        let run = GitHubSyncService::reason_into_shared(&repo, &shared)
            .await
            .expect("reasoning succeeds");

        assert_eq!(run.class_count, 3);
        let engine = routes_handle.read().await;
        assert!(
            engine.has_closure(),
            "the routes' handle now holds a closure"
        );
        let hierarchy = engine.get_subclass_hierarchy().await.unwrap();
        assert!(
            hierarchy.contains(&("urn:t:A".to_string(), "urn:t:C".to_string())),
            "the inferred A ⊑ C reaches the routes: {hierarchy:?}"
        );
        assert!(
            run.asserted_axioms.len() > 2,
            "the asserted copy carries the NarrativeGoldmine property hierarchy too"
        );
    }

    #[tokio::test]
    async fn a_second_run_moves_the_shared_generation_forward() {
        let repo = chain_repo().await;
        let shared = Arc::new(RwLock::new(WhelkInferenceEngine::new()));
        GitHubSyncService::reason_into_shared(&repo, &shared)
            .await
            .unwrap();
        let first = shared.read().await.generation();
        GitHubSyncService::reason_into_shared(&repo, &shared)
            .await
            .unwrap();
        assert!(shared.read().await.generation() > first);
    }

    /// `main` runs on actix's current-thread runtime: reasoning done on that thread would
    /// stall boot and every route for the whole run. The run must leave the thread free.
    #[tokio::test(flavor = "current_thread")]
    async fn reasoning_leaves_the_runtime_thread_free() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let repo = crate::test_helpers::MockOntologyRepository::new();
        const N: usize = 6_000;
        for i in 0..N {
            repo.add_owl_class(&class(&format!("urn:t:C{i}")))
                .await
                .unwrap();
            if i > 0 {
                repo.add_axiom(&sub(
                    &format!("urn:t:C{i}"),
                    &format!("urn:t:C{}", (i - 1) / 3),
                ))
                .await
                .unwrap();
            }
        }
        let shared = Arc::new(RwLock::new(WhelkInferenceEngine::new()));
        let done = Arc::new(AtomicBool::new(false));
        let ticker = {
            let done = done.clone();
            tokio::spawn(async move {
                let mut last = Instant::now();
                let mut max_gap = std::time::Duration::ZERO;
                while !done.load(Ordering::Relaxed) {
                    tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                    max_gap = max_gap.max(last.elapsed());
                    last = Instant::now();
                }
                max_gap
            })
        };
        tokio::task::yield_now().await;
        let started = Instant::now();
        GitHubSyncService::reason_into_shared(&repo, &shared)
            .await
            .unwrap();
        let took = started.elapsed();
        done.store(true, Ordering::Relaxed);
        let max_gap = ticker.await.unwrap();
        assert!(shared.read().await.has_closure());
        assert!(
            max_gap < took / 3,
            "the runtime thread stalled {max_gap:?} of a {took:?} reasoning run"
        );
    }

    #[tokio::test]
    async fn an_empty_store_is_reasoned_and_served_as_entailing_nothing() {
        let store = oxigraph::store::Store::new().expect("in-memory store");
        let repo = OxigraphOntologyRepository::from_store(Arc::new(store));
        let shared = Arc::new(RwLock::new(WhelkInferenceEngine::new()));
        let run = GitHubSyncService::reason_into_shared(&repo, &shared)
            .await
            .unwrap();
        assert_eq!(run.class_count, 0);
        assert!(
            shared.read().await.has_closure(),
            "an empty corpus is loaded, not 'not loaded'"
        );
    }
}

/// ADR-2192: the sync-time switches and the inferred-edge purge set.
#[cfg(test)]
mod sync_switch_tests {
    use super::{stored_inferred_edge_ids, SyncSwitches};
    use crate::services::inferred_edge_materialiser as mat;
    use visionclaw_domain::models::edge::Edge;
    use visionclaw_domain::models::graph::GraphData;

    #[test]
    fn no_document_or_missing_keys_read_as_on() {
        assert_eq!(
            SyncSwitches::from_quality_gates(None),
            SyncSwitches::default()
        );
        let old = serde_json::json!({ "gpuAcceleration": true, "ontologyPhysics": false });
        assert_eq!(
            SyncSwitches::from_quality_gates(Some(&old)),
            SyncSwitches::default()
        );
        assert!(SyncSwitches::default().writes_inferred_edges());
    }

    #[test]
    fn each_stored_false_is_honoured_even_when_other_fields_do_not_parse() {
        // `minFpsThreshold` is malformed: the switch keys are still read.
        let gates = serde_json::json!({
            "minFpsThreshold": "fast",
            "ontologyReasoning": false,
            "materialiseDomainRoots": false,
            "materialiseInferredEdges": true
        });
        let s = SyncSwitches::from_quality_gates(Some(&gates));
        assert!(!s.ontology_reasoning);
        assert!(!s.materialise_domain_roots);
        assert!(s.materialise_inferred_edges);
        assert!(
            !s.writes_inferred_edges(),
            "no reasoning, no inferred edges, whatever the edge switch says"
        );
        let edges_off = serde_json::json!({ "materialiseInferredEdges": false });
        let s = SyncSwitches::from_quality_gates(Some(&edges_off));
        assert!(s.ontology_reasoning && !s.writes_inferred_edges());
    }

    #[test]
    fn the_purge_set_is_exactly_the_inferred_edges() {
        let mut g = GraphData::new();
        let mut asserted = Edge::new(1, 2, 1.0);
        asserted.id = "urn:ngm:edge:1:2:a".into();
        let mut inferred = mat::build_inferred_edge(3, 4);
        inferred.id = "urn:ngm:edge:3:4:i".into();
        let mut inferred2 = mat::build_inferred_edge(5, 4);
        inferred2.id = "urn:ngm:edge:5:4:i".into();
        g.edges.extend([inferred2, asserted, inferred]);
        assert_eq!(
            stored_inferred_edge_ids(&g),
            vec![
                "urn:ngm:edge:3:4:i".to_string(),
                "urn:ngm:edge:5:4:i".to_string()
            ]
        );
    }
}

/// ADR-2204 S2 — the two producers whose weight only the code that builds the
/// edge can show. Rows come from `tests/fixtures/predicate_table.golden`,
/// recorded before the schema existed.
#[cfg(test)]
mod adr_2204_s2_producer_weights {
    use super::*;

    fn golden_bits(prefix: &str) -> u32 {
        let golden = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/predicate_table.golden"),
        )
        .expect("golden fixture");
        let row = golden
            .lines()
            .find(|l| l.starts_with(prefix))
            .unwrap_or_else(|| panic!("no golden row {prefix}"));
        let hex = row.rsplit(" | ").next().unwrap().trim();
        u32::from_str_radix(hex, 16).unwrap()
    }

    #[test]
    fn domain_spoke_weight_is_unchanged() {
        assert_eq!(
            domain_membership_edge(1, 2).weight.to_bits(),
            golden_bits("domain_member spoke")
        );
    }

    #[test]
    fn inferred_edge_weight_and_stamped_label_are_unchanged() {
        let e = mat::build_inferred_edge(1, 2);
        assert_eq!(e.weight.to_bits(), golden_bits("inferred (hierarchical)"));
        assert_eq!(e.edge_type.as_deref(), Some("hierarchical"));
        let schema = RelationSchema::builtin();
        assert_eq!(
            schema
                .relation("inferred")
                .unwrap()
                .stamped_label
                .as_deref(),
            Some(mat::INFERRED_EDGE_TYPE),
            "the schema records the label the materialiser stamps"
        );
    }
}
