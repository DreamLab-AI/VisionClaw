//! OntologyQueryService — Agent read path for ontology-guided intelligence.
//!
//! Provides semantic discovery, enriched note reading, validated Cypher queries,
//! and ontology graph traversal. Agents call these methods via MCP tools to
//! discover relevant vault notes via OWL class hierarchies and Whelk inferences.
//!
//! The vault markdown pages with OKF frontmatter ARE the knowledge graph nodes.
//! Discovery happens via ontology semantics: class hierarchy traversal, Whelk EL++
//! subsumption reasoning, and relationship fan-out (has-part, requires, enables, bridges-to).
//!
//! Every read takes the caller's [`HiddenClasses`] (ADR-060). Its inputs (classes, axioms,
//! property signatures and the Whelk closure) are scrubbed before any answer is computed, so
//! a hidden class reads exactly as one that was never stored: not found, absent from lists,
//! hints, related notes and traversals, and `not_asserted` in `/check`.
//!
//! Scrubbing pairs that name a hidden class is not enough for the Whelk closure: it is
//! computed over the whole store, so `A ⊑ H ⊑ B` yields `A ⊑ B` with `H` hidden. For a gated
//! caller the closure is therefore re-derived over their view ([`ViewReasoner`], ADR-2184 Q1)
//! and only the pairs both closures hold are served. A full-access caller keeps the shared
//! cached closure untouched.

use crate::adapters::whelk_inference_engine::WhelkInferenceEngine;
use crate::services::ontology_view_reasoner::{ViewReasoner, VIEW_REASONING_UNAVAILABLE};
use crate::services::ontology_visibility::HiddenClasses;
use crate::services::schema_service::SchemaService;
use crate::types::ontology_tools::*;
use log::info;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use tokio::sync::RwLock;
use visionclaw_domain::ports::inference_engine::InferenceEngine;
use visionclaw_domain::ports::ontology_repository::{
    AxiomType, OntologyRepository, OwlAxiom, OwlClass,
};
use visionclaw_ontology::open_world::{
    self, BundleLocation, PropertySignature, RelationIndex, SubsumptionIndex,
};

/// Where the generation of the loaded ontology comes from (ADR-2127
/// decision 3).
#[derive(Debug, Clone)]
enum GenerationSource {
    /// Resolve on every reload: the bundle `ONTOLOGY_BUNDLE_DIR` pins, else
    /// the one the vault root's `vault.toml` names, else the store digest.
    Environment,
    /// A fixed bundle location, else the store digest.
    Bundle(BundleLocation),
    /// A caller-supplied generation (tests, or a caller that already knows).
    Fixed(Option<String>),
}

/// Everything derived from one loaded ontology, rebuilt only when the store
/// or the Whelk closure changes.
struct LoadedOntology {
    fingerprint: u64,
    index: SubsumptionIndex,
    relations: RelationIndex,
    asserted: HashSet<(String, String)>,
    generation: Option<String>,
    /// Whether the Whelk engine held a closure when this was built.
    inference_loaded: bool,
    /// Every IRI the axioms and the closure name.
    named: HashSet<String>,
}

impl LoadedOntology {
    /// The open-world scope every answer computed against this carries.
    fn scope(&self) -> AnswerScope {
        AnswerScope::open(self.generation.clone()).with_inference_loaded(self.inference_loaded)
    }
}

pub struct OntologyQueryService {
    ontology_repo: Arc<dyn OntologyRepository>,
    whelk: Arc<RwLock<WhelkInferenceEngine>>,
    schema_service: Arc<SchemaService>,
    generation_source: GenerationSource,
    /// The index and generation of the ontology last seen, keyed by its
    /// fingerprint (ADR-2127 decision 3: answers name the generation they
    /// were computed against, and it refreshes when the ontology reloads).
    loaded: RwLock<Option<Arc<LoadedOntology>>>,
    /// The per-view reasoner gated callers' closures come from (ADR-2184 Q1).
    view_reasoner: Arc<ViewReasoner>,
}

/// The property a relation axiom is about: the object-property predicate or
/// the restriction's `onProperty` (both surfaced by the Oxigraph adapter).
fn axiom_property(a: &OwlAxiom) -> &str {
    a.annotations
        .get("predicate")
        .or_else(|| a.annotations.get("property"))
        .map(String::as_str)
        .unwrap_or("")
}

fn axiom_type_name(a: &OwlAxiom) -> String {
    format!("{:?}", a.axiom_type)
}

impl OntologyQueryService {
    pub fn new(
        ontology_repo: Arc<dyn OntologyRepository>,
        whelk: Arc<RwLock<WhelkInferenceEngine>>,
        schema_service: Arc<SchemaService>,
    ) -> Self {
        Self {
            ontology_repo,
            whelk,
            schema_service,
            generation_source: GenerationSource::Environment,
            loaded: RwLock::new(None),
            view_reasoner: Arc::new(ViewReasoner::new()),
        }
    }

    /// The ontology the answers come from.
    pub fn ontology(&self) -> &dyn OntologyRepository {
        self.ontology_repo.as_ref()
    }

    /// Share `view_reasoner` (and so its per-view cache) with the other ontology routes.
    pub fn with_view_reasoner(mut self, view_reasoner: Arc<ViewReasoner>) -> Self {
        self.view_reasoner = view_reasoner;
        self
    }

    /// Override the generation answers report (tests, or a caller that has
    /// already resolved it).
    pub fn with_generation(mut self, generation: Option<String>) -> Self {
        self.generation_source = GenerationSource::Fixed(generation);
        self
    }

    /// Read the generation from this bundle location instead of the
    /// environment.
    pub fn with_bundle_location(mut self, location: BundleLocation) -> Self {
        self.generation_source = GenerationSource::Bundle(location);
        self
    }

    /// The loaded ontology's index and generation, rebuilt when the asserted
    /// axioms, the class set or the Whelk closure changed since the last call.
    ///
    /// The cache check is cheap. The class set is probed by IRI only
    /// ([`OntologyRepository::class_iris`]) rather than by materialising
    /// every class, and the Whelk closure is keyed on the engine's
    /// [`WhelkInferenceEngine::generation`] counter rather than cloned and
    /// hashed; the hierarchy is read only on a rebuild. The axioms are still
    /// read per call: the Oxigraph store is shared through
    /// `OxigraphOntologyRepository::store()` with direct writers (GitHub sync,
    /// the decision handler, the mutation service), so no repository-side
    /// revision counter would see every change, and a stale index would
    /// answer for a generation that is gone.
    async fn loaded(&self) -> Arc<LoadedOntology> {
        let axioms = self.ontology_repo.get_axioms().await.unwrap_or_default();
        let class_iris = self.ontology_repo.class_iris().await.unwrap_or_default();
        self.loaded_from(axioms, &class_iris).await
    }

    /// The cache key: the asserted axioms, the class set and the Whelk
    /// closure's generation.
    fn fingerprint_of(axioms: &[OwlAxiom], class_iris: &[String], whelk_generation: u64) -> u64 {
        open_world::fingerprint([
            open_world::fingerprint(
                axioms
                    .iter()
                    .map(|a| (axiom_type_name(a), &a.subject, axiom_property(a), &a.object)),
            ),
            open_world::fingerprint(class_iris.iter()),
            whelk_generation,
        ])
    }

    async fn loaded_from(
        &self,
        axioms: Vec<OwlAxiom>,
        class_iris: &[String],
    ) -> Arc<LoadedOntology> {
        let probe = Self::fingerprint_of(&axioms, class_iris, self.whelk.read().await.generation());
        if let Some(current) = self.loaded.read().await.as_ref() {
            if current.fingerprint == probe {
                return current.clone();
            }
        }

        // Rebuild. The generation and the hierarchy are read under one guard,
        // so the key stored names exactly the closure the index was built from.
        let (fingerprint, hierarchy, inference_loaded) = {
            let whelk = self.whelk.read().await;
            let hierarchy: Vec<(String, String)> =
                whelk.get_subclass_hierarchy().await.unwrap_or_default();
            (
                Self::fingerprint_of(&axioms, class_iris, whelk.generation()),
                hierarchy,
                whelk.has_closure(),
            )
        };

        let pairs = axioms.iter().map(|a| (&a.subject, &a.object));
        let pairs = pairs.chain(hierarchy.iter().map(|(sub, sup)| (sub, sup)));
        let mut named: HashSet<&String> = HashSet::new();
        pairs.for_each(|(sub, sup)| named.extend([sub, sup]));
        let named = named.into_iter().cloned().collect();
        let (index, relations, asserted) = Self::indexes(&axioms, hierarchy);
        let generation = match &self.generation_source {
            GenerationSource::Fixed(g) => g.clone(),
            source => {
                let bundle = match source {
                    GenerationSource::Bundle(location) => {
                        open_world::generation_from_location(location)
                    }
                    _ => open_world::generation_from_env(),
                };
                Some(bundle.unwrap_or_else(|| {
                    let types: Vec<String> = axioms.iter().map(axiom_type_name).collect();
                    open_world::store_generation(
                        class_iris.iter().map(String::as_str),
                        axioms.iter().zip(&types).map(|(a, t)| {
                            (
                                t.as_str(),
                                a.subject.as_str(),
                                axiom_property(a),
                                a.object.as_str(),
                            )
                        }),
                    )
                }))
            }
        };
        info!(
            "Ontology query service: loaded generation {:?} ({} axioms, {} classes)",
            generation,
            axioms.len(),
            class_iris.len()
        );
        let fresh = Arc::new(LoadedOntology {
            fingerprint,
            index,
            relations,
            asserted,
            generation,
            inference_loaded,
            named,
        });
        *self.loaded.write().await = Some(fresh.clone());
        fresh
    }

    /// The subsumption and relation indexes, and the asserted `SubClassOf` pairs, over
    /// `axioms` and the Whelk `hierarchy`.
    fn indexes(
        axioms: &[OwlAxiom],
        hierarchy: Vec<(String, String)>,
    ) -> (SubsumptionIndex, RelationIndex, HashSet<(String, String)>) {
        let of_type = |t: AxiomType| {
            axioms
                .iter()
                .filter(move |a| a.axiom_type == t)
                .map(|a| (a.subject.clone(), a.object.clone()))
        };
        let asserted: Vec<(String, String)> = of_type(AxiomType::SubClassOf).collect();
        let index = SubsumptionIndex::new(
            asserted.clone(),
            hierarchy,
            of_type(AxiomType::DisjointWith),
        );
        let relations = RelationIndex::new(
            axioms
                .iter()
                .filter(|a| {
                    matches!(
                        a.axiom_type,
                        AxiomType::ObjectPropertyAssertion | AxiomType::SomeValuesFrom
                    ) && !axiom_property(a).is_empty()
                })
                .map(|a| {
                    (
                        a.subject.clone(),
                        axiom_property(a).to_string(),
                        a.object.clone(),
                    )
                }),
            of_type(AxiomType::SubPropertyOf),
        );
        (index, relations, asserted.into_iter().collect())
    }

    /// The Whelk `(sub, sup)` pairs `hidden`'s caller may be served. With nothing hidden this
    /// is the shared engine's closure, as before. Otherwise it is the pairs of that closure
    /// that the caller's own view also derives ([`ViewReasoner::closure`]), so no pair reached
    /// only through a hidden class survives and a gated answer never states more than the
    /// full-access one. An engine holding no closure serves no inference to anyone, so the
    /// view is not reasoned over then. A failure of the view's reasoning is an `Err`
    /// ([`VIEW_REASONING_UNAVAILABLE`]), never the whole-store closure. The flag says whether
    /// the engine held a closure, read under the same guard as the pairs.
    async fn hierarchy_for(
        &self,
        hidden: &HiddenClasses,
    ) -> Result<(Vec<(String, String)>, bool), String> {
        let (whole, inference_loaded) = {
            let whelk = self.whelk.read().await;
            (
                whelk.get_subclass_hierarchy().await.unwrap_or_default(),
                whelk.has_closure(),
            )
        };
        let names_hidden =
            |(sub, sup): &(String, String)| hidden.contains(sub) || hidden.contains(sup);
        if whole.is_empty() || (hidden.is_empty() && !whole.iter().any(names_hidden)) {
            return Ok((whole, inference_loaded));
        }
        let view: HashSet<(String, String)> = self
            .view_reasoner
            .closure(self.ontology_repo.as_ref(), hidden)
            .await?
            .hierarchy()
            .into_iter()
            .collect();
        Ok((
            hidden.pairs(whole.into_iter().filter(|p| view.contains(p)).collect()),
            inference_loaded,
        ))
    }

    /// The loaded ontology as `hidden`'s caller may see it. With nothing hidden this is the
    /// shared cached index ([`Self::loaded_for`] when the caller already holds the class list,
    /// else [`Self::loaded`]). Otherwise it is built for this request from the visible axioms
    /// and [`Self::hierarchy_for`] the caller, and is never cached here (the view's closure is
    /// cached by the [`ViewReasoner`]), so the shared index stays whole for full-access
    /// callers. The generation is the corpus's own. For a gated caller an unreadable store or
    /// a failed view reasoning is an `Err`, never a partial or whole-store index.
    async fn loaded_hiding(
        &self,
        hidden: &HiddenClasses,
        classes: Option<&[OwlClass]>,
    ) -> Result<Arc<LoadedOntology>, String> {
        if hidden.is_empty() {
            let whole = match classes {
                Some(classes) => self.loaded_for(classes).await,
                None => self.loaded().await,
            };
            if !whole.named.iter().any(|iri| hidden.contains(iri)) {
                return Ok(whole);
            }
        }
        let generation = self.loaded().await.generation.clone();
        let axioms = hidden.axioms(
            self.ontology_repo
                .get_axioms()
                .await
                .map_err(|e| format!("{VIEW_REASONING_UNAVAILABLE}: {e}"))?,
        );
        let (hierarchy, inference_loaded) = self.hierarchy_for(hidden).await?;
        let (index, relations, asserted) = Self::indexes(&axioms, hierarchy);
        Ok(Arc::new(LoadedOntology {
            fingerprint: 0,
            index,
            relations,
            asserted,
            generation,
            inference_loaded,
            named: HashSet::new(),
        }))
    }

    /// ADR-2127 decision 3: the open-world scope every answer carries, so an
    /// empty result reads as "the corpus is silent at this generation". The
    /// generation is that of the ontology currently loaded.
    pub async fn answer_scope(&self) -> AnswerScope {
        self.loaded().await.scope()
    }

    /// ADR-2127 decision 2: is `subject` ⊑ `class`? Answers `entailed`
    /// (asserted or Whelk-entailed, with its basis), `entailed_false` (an
    /// `owl:disjointWith` between the two sides, with the witness pair), or
    /// `not_asserted` — never a boolean.
    pub async fn check_membership(
        &self,
        subject: &str,
        class: &str,
        hidden: &HiddenClasses,
    ) -> Result<MembershipCheck, String> {
        info!("Ontology check_membership: '{}' ⊑ '{}'", subject, class);
        let loaded = self.loaded_hiding(hidden, None).await?;
        Ok(loaded.index.membership(subject, class, loaded.scope()))
    }

    /// ADR-2127 decision 2, relation form: does `subject` stand in `property`
    /// to `object`? `entailed` when the edge is asserted or follows from one
    /// through the class and property hierarchies; `entailed_false` only when
    /// `property` (or a super-property) declares a domain or range the subject
    /// or object is entailed-disjoint with; otherwise `not_asserted`.
    pub async fn check_relation(
        &self,
        subject: &str,
        property: &str,
        object: &str,
        hidden: &HiddenClasses,
    ) -> Result<RelationCheck, String> {
        info!(
            "Ontology check_relation: '{}' {} '{}'",
            subject, property, object
        );
        let loaded = self.loaded_hiding(hidden, None).await?;
        let properties = self
            .ontology_repo
            .list_owl_properties()
            .await
            .map_err(|e| format!("Failed to list properties: {}", e))?;
        let signatures: HashMap<String, PropertySignature> = hidden
            .properties(properties)
            .into_iter()
            .filter(|p| !p.domain.is_empty() || !p.range.is_empty())
            .map(|p| {
                (
                    p.iri,
                    PropertySignature {
                        domain: p.domain,
                        range: p.range,
                    },
                )
            })
            .collect();
        Ok(loaded.relations.relation(
            &loaded.index,
            &signatures,
            subject,
            property,
            object,
            loaded.scope(),
        ))
    }

    /// Breadth-first walk from `start_iri` along each note's related notes.
    /// Every edge carries the basis of the relation it walked (ADR-2127); an
    /// unknown start yields an empty, open-scoped result rather than an error.
    pub async fn traverse(
        &self,
        start_iri: &str,
        max_depth: usize,
        rel_filter: Option<&[String]>,
        hidden: &HiddenClasses,
    ) -> Result<TraversalResult, String> {
        let mut nodes = Vec::new();
        let mut edges = Vec::new();
        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();

        queue.push_back((start_iri.to_string(), 0usize));
        visited.insert(start_iri.to_string());

        // One snapshot for the whole walk: the classes are listed and the
        // index looked up once, not once per visited node.
        let all_classes = hidden.classes_with_page_text(
            self.ontology_repo
                .list_owl_classes()
                .await
                .unwrap_or_default(),
        );
        let loaded = self.loaded_hiding(hidden, Some(&all_classes)).await?;

        while let Some((current_iri, depth)) = queue.pop_front() {
            if depth > max_depth {
                continue;
            }
            match self
                .read_note_in(&loaded, &all_classes, &current_iri, hidden)
                .await
            {
                Ok(note) => {
                    nodes.push(TraversalNode {
                        iri: note.iri.clone(),
                        preferred_term: note.preferred_term.clone(),
                        domain: note.ontology_metadata.domain.clone(),
                        depth,
                    });
                    for related in &note.related_notes {
                        let rel_type = &related.relationship_type;
                        let should_follow = rel_filter
                            .map(|types| types.iter().any(|t| t == rel_type))
                            .unwrap_or(true);
                        if !should_follow {
                            continue;
                        }
                        edges.push(TraversalEdge {
                            source_iri: current_iri.clone(),
                            target_iri: related.iri.clone(),
                            relationship_type: rel_type.clone(),
                            basis: related.basis,
                        });
                        if depth < max_depth && visited.insert(related.iri.clone()) {
                            queue.push_back((related.iri.clone(), depth + 1));
                        }
                    }
                }
                Err(e) => {
                    // Skip nodes that can't be read (may not exist)
                    log::debug!("Traversal: skipping {} — {}", current_iri, e);
                }
            }
        }

        Ok(TraversalResult {
            start_iri: start_iri.to_string(),
            nodes,
            edges,
            scope: loaded.scope(),
        })
    }

    /// [`Self::loaded`] for a class list the caller already holds.
    async fn loaded_for(&self, classes: &[OwlClass]) -> Arc<LoadedOntology> {
        let axioms = self.ontology_repo.get_axioms().await.unwrap_or_default();
        let class_iris: Vec<String> = classes.iter().map(|c| c.iri.clone()).collect();
        self.loaded_from(axioms, &class_iris).await
    }

    /// Semantic discovery: find relevant notes via class hierarchy + Whelk inference.
    ///
    /// 1. Keyword match against OwlClass preferred_term/label
    /// 2. Expand via Whelk transitive closure (subclasses + superclasses)
    /// 3. Follow semantic relationships (has-part, requires, enables, bridges-to)
    /// 4. Score and rank results
    pub async fn discover(
        &self,
        query: &str,
        limit: usize,
        domain_filter: Option<&str>,
        hidden: &HiddenClasses,
    ) -> Result<Vec<DiscoveryResult>, String> {
        info!(
            "Ontology discover: query='{}', limit={}, domain={:?}",
            query, limit, domain_filter
        );

        // Step 1: Get all OWL classes
        let classes = hidden.classes_with_page_text(
            self.ontology_repo
                .list_owl_classes()
                .await
                .map_err(|e| format!("Failed to list classes: {}", e))?,
        );

        // Step 2: Keyword matching — score each class against query terms
        let query_terms: Vec<String> = query
            .to_lowercase()
            .split_whitespace()
            .map(|s| s.to_string())
            .collect();

        let mut scored: Vec<(f32, crate::ports::ontology_repository::OwlClass, bool)> = Vec::new();

        for class in &classes {
            // Domain filter
            if let Some(domain) = domain_filter {
                if class.source_domain.as_deref() != Some(domain) {
                    continue;
                }
            }

            let term = class.preferred_term.as_deref().unwrap_or("");
            let label = class.label.as_deref().unwrap_or("");
            let description = class.description.as_deref().unwrap_or("");

            let text = format!("{} {} {}", term, label, description).to_lowercase();

            let keyword_score: f32 = query_terms
                .iter()
                .map(|t| if text.contains(t.as_str()) { 1.0 } else { 0.0 })
                .sum::<f32>()
                / query_terms.len().max(1) as f32;

            if keyword_score > 0.0 {
                let quality = class.quality_score.unwrap_or(0.5);
                let authority = class.authority_score.unwrap_or(0.5);
                let combined = keyword_score * 0.4 + quality * 0.3 + authority * 0.2 + 0.1;
                scored.push((combined, class.clone(), false));
            }
        }

        // Step 3: Whelk expansion — for top matches, include subclasses via inference.
        // A gated caller expands only along pairs their own view derives (ADR-2184 Q1).
        let (hierarchy, _) = self.hierarchy_for(hidden).await?;

        // Build parent->children and child->parents maps
        let mut children_of: HashMap<String, HashSet<String>> = HashMap::new();
        let mut parents_of: HashMap<String, HashSet<String>> = HashMap::new();
        for (child, parent) in &hierarchy {
            children_of
                .entry(parent.clone())
                .or_default()
                .insert(child.clone());
            parents_of
                .entry(child.clone())
                .or_default()
                .insert(parent.clone());
        }

        let matched_iris: HashSet<String> = scored.iter().map(|(_, c, _)| c.iri.clone()).collect();

        // Expand: add subclasses of matched classes (depth 2)
        let mut expansion_iris: HashSet<String> = HashSet::new();
        for iri in &matched_iris {
            if let Some(children) = children_of.get(iri) {
                for child in children {
                    if !matched_iris.contains(child) {
                        expansion_iris.insert(child.clone());
                        // depth 2
                        if let Some(grandchildren) = children_of.get(child) {
                            for gc in grandchildren {
                                expansion_iris.insert(gc.clone());
                            }
                        }
                    }
                }
            }
        }

        // Look up expanded classes and add with lower score
        for class in &classes {
            if expansion_iris.contains(&class.iri) {
                let quality = class.quality_score.unwrap_or(0.5);
                let combined = 0.2 + quality * 0.3; // Lower base score for inferred results
                scored.push((combined, class.clone(), true));
            }
        }

        // Step 4: Sort by score descending, dedup, limit
        // Score descending, then IRI ascending so equal scores rank deterministically
        // rather than in whatever order the store emitted the classes.
        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.iri.cmp(&b.1.iri))
        });

        let mut seen = HashSet::new();
        let results: Vec<DiscoveryResult> = scored
            .into_iter()
            .filter(|(_, c, _)| seen.insert(c.iri.clone()))
            .take(limit)
            .map(|(score, class, inferred)| {
                let definition = class
                    .description
                    .as_deref()
                    .unwrap_or("")
                    .chars()
                    .take(200)
                    .collect();

                DiscoveryResult {
                    iri: class.iri.clone(),
                    preferred_term: class.preferred_term.clone().unwrap_or_default(),
                    definition_summary: definition,
                    relevance_score: score,
                    quality_score: class.quality_score.unwrap_or(0.0),
                    domain: class.source_domain.clone().unwrap_or_default(),
                    relationships: Vec::new(), // Populated in step 3 extension
                    whelk_inferred: inferred,
                    basis: if inferred {
                        FactBasis::Inferred
                    } else {
                        FactBasis::Asserted
                    },
                }
            })
            .collect();

        info!("Ontology discover: found {} results", results.len());
        Ok(results)
    }

    /// Read a note with full ontology context: markdown, metadata, Whelk axioms, related notes.
    pub async fn read_note(
        &self,
        iri: &str,
        hidden: &HiddenClasses,
    ) -> Result<EnrichedNote, String> {
        let all_classes = hidden.classes_with_page_text(
            self.ontology_repo
                .list_owl_classes()
                .await
                .unwrap_or_default(),
        );
        let loaded = self.loaded_hiding(hidden, Some(&all_classes)).await?;
        self.read_note_in(&loaded, &all_classes, iri, hidden).await
    }

    /// [`Self::read_note`] against an already-loaded index and class list, both already
    /// scrubbed for `hidden` but for the page text of the classes.
    async fn read_note_in(
        &self,
        loaded: &LoadedOntology,
        all_classes: &[OwlClass],
        iri: &str,
        hidden: &HiddenClasses,
    ) -> Result<EnrichedNote, String> {
        info!("Ontology read_note: iri='{}'", iri);

        // Fetch OwlClass from Oxigraph
        let class = hidden
            .class(
                self.ontology_repo
                    .get_owl_class(iri)
                    .await
                    .map_err(|e| format!("Failed to get class: {}", e))?,
            )
            .ok_or_else(|| format!("Class not found: {}", iri))?;

        // ADR-2127: the closure (Whelk ∪ asserted) gives each axiom and each
        // related note its basis. An axiom both asserted and in the closure is
        // reported once, as asserted. The subject's ancestors and descendants
        // are walked once (`subject_view`), not once per class.
        let view = loaded.index.subject_view(iri);

        let mut whelk_axioms: Vec<InferredAxiomSummary> = Vec::new();

        // Every SubClassOf this class is entailed into but not asserted with.
        for ancestor in view.ancestors() {
            if ancestor == iri
                || loaded
                    .asserted
                    .contains(&(iri.to_string(), ancestor.clone()))
            {
                continue;
            }
            whelk_axioms.push(InferredAxiomSummary {
                axiom_type: "SubClassOf".to_string(),
                subject: iri.to_string(),
                object: ancestor.clone(),
                is_inferred: true,
                basis: FactBasis::Inferred,
            });
        }

        // Asserted axioms from the repo
        let asserted = hidden.axioms(
            self.ontology_repo
                .get_class_axioms(iri)
                .await
                .unwrap_or_default(),
        );

        for axiom in &asserted {
            whelk_axioms.push(InferredAxiomSummary {
                axiom_type: format!("{:?}", axiom.axiom_type),
                subject: axiom.subject.clone(),
                object: axiom.object.clone(),
                is_inferred: false,
                basis: FactBasis::Asserted,
            });
        }

        // Related notes: classes connected by subsumption either way, each
        // with the direction and basis of that particular edge.
        let related_notes: Vec<RelatedNote> = all_classes
            .iter()
            .filter(|c| c.iri != iri)
            .filter_map(|c| {
                let (direction, basis) = view
                    .basis_to(&c.iri)
                    .map(|b| ("outgoing", b))
                    .or_else(|| view.basis_from(&c.iri).map(|b| ("incoming", b)))?;
                let summary = hidden
                    .text(c.markdown_content.clone().unwrap_or_default())
                    .chars()
                    .take(150)
                    .collect();
                Some(RelatedNote {
                    iri: c.iri.clone(),
                    preferred_term: c.preferred_term.clone().unwrap_or_default(),
                    relationship_type: "SubClassOf".to_string(),
                    direction: direction.to_string(),
                    summary,
                    basis,
                })
            })
            .take(10) // Limit related notes
            .collect();

        // Get schema context for query grounding
        let schema = self.schema_service.get_schema().await;
        let schema_context = schema.to_llm_context();

        Ok(EnrichedNote {
            iri: class.iri.clone(),
            term_id: class.term_id.clone().unwrap_or_default(),
            preferred_term: class.preferred_term.clone().unwrap_or_default(),
            markdown_content: class.markdown_content.clone().unwrap_or_default(),
            ontology_metadata: OntologyMetadata {
                owl_class: class.iri.clone(),
                physicality: class.owl_physicality.clone().unwrap_or_default(),
                role: class.owl_role.clone().unwrap_or_default(),
                domain: class.source_domain.clone().unwrap_or_default(),
                quality_score: class.quality_score.unwrap_or(0.0),
                authority_score: class.authority_score.unwrap_or(0.0),
                maturity: class.maturity.clone().unwrap_or_default(),
                status: class.status.clone().unwrap_or_default(),
                parent_classes: class.parent_classes.clone(),
                // Authored parents: the closure's further ancestors are the
                // inferred axioms above.
                parents: class
                    .parent_classes
                    .iter()
                    .map(|parent| ParentClass {
                        iri: parent.clone(),
                        basis: FactBasis::Asserted,
                    })
                    .collect(),
            },
            whelk_axioms,
            related_notes,
            schema_context,
        })
    }

    /// Validate a Cypher query against the OWL schema and execute if valid.
    pub async fn validate_and_execute_cypher(
        &self,
        cypher: &str,
        hidden: &HiddenClasses,
    ) -> Result<CypherValidationResult, String> {
        info!(
            "Ontology validate_cypher: '{}'",
            cypher.chars().take(100).collect::<String>()
        );

        let mut errors = Vec::new();
        let mut hints = Vec::new();

        // Get known classes and properties for validation
        let classes = hidden.classes_with_page_text(
            self.ontology_repo
                .list_owl_classes()
                .await
                .unwrap_or_default(),
        );
        let known_iris: HashSet<String> = classes.iter().map(|c| c.iri.clone()).collect();
        // Ordered, so the nearest-term hint breaks distance ties alphabetically rather than
        // by hash order.
        let known_terms: BTreeMap<String, String> = classes
            .iter()
            .filter_map(|c| {
                c.preferred_term
                    .as_ref()
                    .map(|t| (t.to_lowercase(), c.iri.clone()))
            })
            .collect();

        // Basic validation: check if referenced labels exist in ontology
        // Extract labels from MATCH (n:Label) patterns
        let label_re = regex::Regex::new(r"\((\w+):(\w+)\)").unwrap_or_else(|_| {
            regex::Regex::new(r"x").expect("single-char fallback regex is always valid")
        });

        for cap in label_re.captures_iter(cypher) {
            if let Some(label) = cap.get(2) {
                let label_str = label.as_str();
                // Check if it's a known OWL class (by IRI suffix or preferred_term)
                let is_known = known_iris.iter().any(|iri| iri.ends_with(label_str))
                    || known_terms.contains_key(&label_str.to_lowercase())
                    || label_str == "OwlClass"
                    || label_str == "OntologyProposal"
                    || label_str == "Node";

                if !is_known {
                    errors.push(format!(
                        "Unknown label '{}' — not found in ontology",
                        label_str
                    ));

                    // Find closest match for hint
                    let closest = known_terms
                        .keys()
                        .min_by_key(|k| levenshtein_distance(k, &label_str.to_lowercase()))
                        .cloned();

                    if let Some(closest_term) = closest {
                        if let Some(closest_iri) = known_terms.get(&closest_term) {
                            hints.push(format!(
                                "Did you mean '{}' ({})?",
                                closest_term, closest_iri
                            ));
                        }
                    }
                }
            }
        }

        Ok(CypherValidationResult {
            valid: errors.is_empty(),
            errors,
            hints,
        })
    }

    /// Get LLM-friendly schema context for query grounding
    pub async fn get_schema_context(&self) -> String {
        let schema = self.schema_service.get_schema().await;
        schema.to_llm_context()
    }
}

/// Simple Levenshtein distance for fuzzy matching
fn levenshtein_distance(a: &str, b: &str) -> usize {
    let a_len = a.len();
    let b_len = b.len();
    let mut matrix = vec![vec![0usize; b_len + 1]; a_len + 1];

    for (i, row) in matrix.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in matrix[0].iter_mut().enumerate() {
        *cell = j;
    }

    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();

    for i in 1..=a_len {
        for j in 1..=b_len {
            let cost = if a_chars[i - 1] == b_chars[j - 1] {
                0
            } else {
                1
            };
            matrix[i][j] = (matrix[i - 1][j] + 1)
                .min(matrix[i][j - 1] + 1)
                .min(matrix[i - 1][j - 1] + cost);
        }
    }

    matrix[a_len][b_len]
}
